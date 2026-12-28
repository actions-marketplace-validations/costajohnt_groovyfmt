//! Names that don't follow a pattern, as CodeNarc's rules of the same names look for them.
//! All are off by default: which names a project uses is its own choice, and `[lint]` says
//! which (`options`).

use super::ast::{annotations, has_modifier};
use super::options::{Opt, Options, Preset, RuleOptions, whole_path};
use super::pattern::Counted;
use super::themes::{On, TypeNames, is_type, name_of};
use super::{Rule, Violation, at, quoted};
use crate::text;
use std::path::Path;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    Rule {
        name: "AbstractClassName",
        default: false,
        description: "an abstract class whose name doesn't match the `regex` option; without one the rule does nothing",
        why: "Some projects mark an abstract class in its name (`AbstractParser`), so that a reader knows it can't be made.",
        bad: "abstract class Parser {\n    abstract void parse()\n}",
        good: "abstract class AbstractParser {\n    abstract void parse()\n}",
        fixable: false,
    },
    Rule {
        name: "ClassName",
        default: false,
        description: "a class, interface, trait, enum, record or annotation whose name doesn't start with a capital letter, or has something other than letters, digits and `_` in it",
        why: "Groovy tells a type from a variable or a call by the capital letter in places, and so does a reader.",
        bad: "class orderService {\n    int count\n}",
        good: "class OrderService {\n    int count\n}",
        fixable: false,
    },
    Rule {
        name: "FieldName",
        default: false,
        description: "a field (with `private`, `protected` or `public`, in an interface, or an enum's constant) not named like `orderCount`, or like `MAX_COUNT` when it is `static final`",
        why: "The usual names tell a constant from a field that changes.",
        bad: "class Counter {\n    private int order_count\n    private static final int maxCount = 5\n}",
        good: "class Counter {\n    private int orderCount\n    private static final int MAX_COUNT = 5\n}",
        fixable: false,
    },
    Rule {
        name: "InterfaceName",
        default: false,
        description: "an interface or annotation whose name doesn't match the `regex` option; without one the rule does nothing",
        why: "Some projects mark an interface in its name.",
        bad: "interface Parser {\n    void parse()\n}",
        good: "interface IParser {\n    void parse()\n}",
        fixable: false,
    },
    Rule {
        name: "MethodName",
        default: false,
        description: "a method whose name doesn't start with a small letter, or has something other than letters, digits and `_` in it",
        why: "A capital letter reads as a class, and Groovy itself takes `Name(x)` in places for one. A Spock feature has a sentence for a name: leave specifications out with `doNotApplyToClassNames = \"*Spec\"`.",
        bad: "class Mailer {\n    void Send() {\n        post()\n    }\n}",
        good: "class Mailer {\n    void send() {\n        post()\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "PackageName",
        default: false,
        description: "a package name with anything but small letters, digits and dots in it",
        why: "A package is a directory, and names that differ only in case are one directory on some systems and two on others.",
        bad: "package org.example.orderService\n\nclass Order { }",
        good: "package org.example.orders\n\nclass Order { }",
        fixable: false,
    },
    Rule {
        name: "PackageNameMatchesFilePath",
        default: false,
        description: "a package that isn't the directory the file is in, from the project's `groupId` on; without that option the rule does nothing",
        why: "Groovy compiles the file all the same, but tools and readers look for a class where its package says.",
        bad: "package org.example.orders\n\nclass Order { }",
        good: "class Order { }",
        fixable: false,
    },
    Rule {
        name: "ParameterName",
        default: false,
        description: "a parameter of a method, constructor, closure or lambda not named like `orderCount`",
        why: "A capital letter reads as a class or a constant.",
        bad: "void send(String Receiver) {\n    post(Receiver)\n}",
        good: "void send(String receiver) {\n    post(receiver)\n}",
        fixable: false,
    },
    Rule {
        name: "PropertyName",
        default: false,
        description: "a property (a field without `private`, `protected` or `public`) not named like `orderCount`, or like `MAX_COUNT` when it is `static final`",
        why: "Groovy makes a getter and a setter from a property's name, and callers use both.",
        bad: "class Order {\n    String Customer_name\n}",
        good: "class Order {\n    String customerName\n}",
        fixable: false,
    },
    Rule {
        name: "VariableName",
        default: false,
        description: "a local variable not named like `orderCount` (not a script's `@Field`)",
        why: "A capital letter reads as a class or a constant.",
        bad: "def Total = count()\nprintln Total",
        good: "def total = count()\nprintln total",
        fixable: false,
    },
];

/// What most of the names here are compared with, CodeNarc's defaults.
const VARIABLE: Preset = Preset::Regex("[a-z][a-zA-Z0-9]*");
const CONSTANT: Preset = Preset::Regex("[A-Z][A-Z0-9_]*");

const fn regex(default: Preset) -> Opt {
    Opt {
        name: "regex",
        default,
        about: "what the whole name has to match",
    }
}

const fn ignored(name: &'static str, default: &'static str) -> Opt {
    Opt {
        name,
        default: Preset::Names(default),
        about: "names to leave alone",
    }
}

const STATIC: Opt = Opt {
    name: "staticRegex",
    default: Preset::Regex(""),
    about: "what a static one has to match instead",
};
const FINAL: Opt = Opt {
    name: "finalRegex",
    default: Preset::Regex(""),
    about: "what a final one has to match instead",
};
const STATIC_FINAL: Opt = Opt {
    name: "staticFinalRegex",
    default: CONSTANT,
    about: "what a static final one has to match instead",
};

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "AbstractClassName",
        options: &[regex(Preset::Regex(""))],
    },
    RuleOptions {
        rule: "ClassName",
        options: &[regex(Preset::Regex(r"([A-Z]\w*\$?)*"))],
    },
    RuleOptions {
        rule: "FieldName",
        options: &[
            regex(VARIABLE),
            STATIC,
            FINAL,
            STATIC_FINAL,
            Opt {
                name: "privateStaticFinalRegex",
                default: Preset::Regex(""),
                about: "what a private static final one has to match instead",
            },
            ignored("ignoreFieldNames", "serialVersionUID"),
        ],
    },
    RuleOptions {
        rule: "InterfaceName",
        options: &[regex(Preset::Regex(""))],
    },
    RuleOptions {
        rule: "MethodName",
        options: &[
            regex(Preset::Regex(r"[a-z]\w*")),
            ignored("ignoreMethodNames", ""),
        ],
    },
    RuleOptions {
        rule: "PackageName",
        options: &[
            regex(Preset::Regex(r"[a-z]+[a-z0-9]*(\.[a-z0-9]+)*")),
            Opt {
                name: "packageNameRequired",
                default: Preset::Bool(false),
                about: "whether to report a file without a package",
            },
        ],
    },
    RuleOptions {
        rule: "PackageNameMatchesFilePath",
        options: &[Opt {
            name: "groupId",
            default: Preset::Text(""),
            about: "what the packages of the project start with (`org.example`)",
        }],
    },
    RuleOptions {
        rule: "ParameterName",
        options: &[regex(VARIABLE), ignored("ignoreParameterNames", "")],
    },
    RuleOptions {
        rule: "PropertyName",
        options: &[
            regex(VARIABLE),
            STATIC,
            FINAL,
            STATIC_FINAL,
            ignored("ignorePropertyNames", ""),
        ],
    },
    RuleOptions {
        rule: "VariableName",
        options: &[regex(VARIABLE), FINAL, ignored("ignoreVariableNames", "")],
    },
];

const TYPES: On = On::of(&["AbstractClassName", "ClassName", "InterfaceName"]);
const FIELDS: On = On::of(&["FieldName", "PropertyName"]);
const METHODS: On = On::of(&["MethodName"]);
const PARAMETERS: On = On::of(&["ParameterName"]);
const VARIABLES: On = On::of(&["VariableName"]);
const PACKAGES: On = On::of(&["PackageName", "PackageNameMatchesFilePath"]);

const PRIMITIVES: &[&str] = &[
    "boolean", "byte", "char", "double", "float", "int", "long", "short",
];

/// A class around the node at hand.
struct Class {
    end: usize,
    /// Its place in the file's `TypeNames`; an anonymous class has that of the type around it.
    name: Option<usize>,
    anonymous: bool,
    interface: bool,
}

/// `nodes`: every node of the file, in preorder.
pub(super) fn check(
    path: &Path,
    src: &str,
    on: On,
    options: &Options,
    nodes: &[Node],
    v: &mut Vec<Violation>,
) {
    let names = Names { src, options };
    let mut types = TypeNames::default();
    let mut around: Vec<Class> = Vec::new();
    let mut package = None;
    for &n in nodes {
        while around.pop_if(|c| c.end <= n.start_byte()).is_some() {}
        let kind = n.kind();
        match kind {
            "package_declaration" => package = package.or(n.child_by_field_name("name")),
            "enum_constant" | "object_creation_expression" => {
                if kind == "enum_constant" && on.any(FIELDS) {
                    names.field("FieldName", n, [false, true, true], v);
                }
                if n.child_by_field_name("body").is_some() {
                    around.push(Class {
                        end: n.end_byte(),
                        name: around.last().and_then(|c| c.name),
                        anonymous: true,
                        interface: false,
                    });
                }
            }
            "field_declaration" if on.any(FIELDS) => {
                let interface = around.last().is_some_and(|c| c.interface);
                let private = has_modifier(n, "private");
                let modified = private || has_modifier(n, "protected") || has_modifier(n, "public");
                let rule = if modified || interface {
                    "FieldName"
                } else {
                    "PropertyName"
                };
                let is_static = interface || has_modifier(n, "static");
                let is_final = interface || has_modifier(n, "final");
                names.field(rule, n, [private, is_static, is_final], v);
            }
            "record_component" if on.any(FIELDS) => {
                names.field("PropertyName", n, [false, false, true], v);
            }
            "method_declaration" | "constructor_declaration" if on.any(METHODS) => {
                // a method without a type or `def` reads as a constructor
                let class = around.last().filter(|c| !c.anonymous);
                let own = class.and_then(|c| c.name).map_or("", |c| types.own(c));
                if kind == "method_declaration" || own != name_of(src, n) {
                    let re = options.regex("MethodName", "regex");
                    names.check("MethodName", "ignoreMethodNames", n, re, v);
                }
            }
            "formal_parameter" | "closure_parameter" if on.any(PARAMETERS) => {
                let (rule, ignored) = ("ParameterName", "ignoreParameterNames");
                match options.regex(rule, "regex") {
                    // the only one of a lambda, without parentheses
                    Some(re) if n.named_child_count() == 0 => names.name(rule, ignored, n, re, v),
                    re => names.check(rule, ignored, n, re, v),
                }
            }
            "local_variable_declaration" | "multi_assignment_declaration" | "resource"
                if on.any(VARIABLES) && !annotations(src, n).contains(&"Field") =>
            {
                names.variables(n, has_modifier(n, "final"), v);
            }
            "command_chain" if on.any(VARIABLES) => names.untold(n, v),
            _ if is_type(kind) || kind == "annotation_type_declaration" => {
                let own = name_of(src, n);
                let name = types.add(own, around.last().and_then(|c| c.name));
                let interface = matches!(
                    kind,
                    "interface_declaration" | "annotation_type_declaration"
                );
                if on.any(TYPES) {
                    let full = types.full(name);
                    names.of_type("ClassName", n, &full, v);
                    if interface {
                        names.of_type("InterfaceName", n, &full, v);
                    } else if has_modifier(n, "abstract") {
                        names.of_type("AbstractClassName", n, &full, v);
                    }
                }
                around.push(Class {
                    end: n.end_byte(),
                    name: Some(name),
                    anonymous: false,
                    interface,
                });
            }
            _ => {}
        }
    }
    if !on.any(PACKAGES) {
        return;
    }
    let Some(package) = package else {
        // reported where the package would be
        if options.bool("PackageName", "packageNameRequired")
            && let Some(first) = nodes[1..].iter().find(|n| !super::ast::is_comment(**n))
        {
            v.push(at(*first, "PackageName", "the file has no package".into()));
        }
        return;
    };
    let name: String = text(package, src).split_whitespace().collect();
    if let Some(re) = options.regex("PackageName", "regex")
        && !re.matches(&name)
    {
        v.push(at(package, "PackageName", mismatch(&name, re)));
    }
    if let Some(group) = options.text("PackageNameMatchesFilePath", "groupId")
        && let Some(whole) = whole_path(path)
        && let Some((directory, _)) = whole.rsplit_once('/')
    {
        let rule = "PackageNameMatchesFilePath";
        match name.find(group) {
            None => v.push(at(
                package,
                rule,
                format!("the package isn't in {}", quoted(group)),
            )),
            Some(from) if !directory.replace('/', ".").ends_with(&name[from..]) => {
                let want = name[from..].replace('.', "/");
                v.push(at(
                    package,
                    rule,
                    format!("the file isn't in {}", quoted(&want)),
                ));
            }
            Some(_) => {}
        }
    }
}

fn mismatch(name: &str, re: Counted) -> String {
    let (name, re) = (quoted(name), quoted(re.text()));
    format!("the name {name} doesn't match {re}")
}

struct Names<'t, 'o> {
    src: &'t str,
    options: &'o Options,
}

impl Names<'_, '_> {
    /// Reports each name that `d` declares and `re` doesn't match, but for those that the
    /// option `ignored` lists.
    fn check(
        &self,
        rule: &'static str,
        ignored: &'static str,
        d: Node,
        re: Option<Counted>,
        v: &mut Vec<Violation>,
    ) {
        let Some(re) = re else { return };
        let mut c = d.walk();
        let named = d.children_by_field_name("name", &mut c);
        let mut c = d.walk();
        let declarators = d
            .named_children(&mut c)
            .filter(|k| k.kind() == "variable_declarator")
            .filter_map(|k| k.child_by_field_name("name"));
        for n in named.chain(declarators) {
            self.name(rule, ignored, n, re, v);
        }
    }

    fn name(
        &self,
        rule: &'static str,
        ignored: &'static str,
        n: Node,
        re: Counted,
        v: &mut Vec<Violation>,
    ) {
        let mut name = text(n, self.src);
        if n.kind() == "quoted_identifier" {
            name = name.trim_matches(['\'', '"']);
        }
        if !re.matches(name) && !self.options.names(rule, ignored, name) {
            v.push(at(n, rule, mismatch(name, re)));
        }
    }

    /// FieldName or PropertyName for the fields `d` declares.
    fn field(
        &self,
        rule: &'static str,
        d: Node,
        [is_private, is_static, is_final]: [bool; 3],
        v: &mut Vec<Violation>,
    ) {
        let field = rule == "FieldName";
        let re = [
            (
                "privateStaticFinalRegex",
                field && is_private && is_static && is_final,
            ),
            ("staticFinalRegex", is_static && is_final),
            ("finalRegex", is_final),
            ("staticRegex", is_static),
            ("regex", true),
        ]
        .into_iter()
        .filter(|(_, applies)| *applies)
        .find_map(|(option, _)| self.options.regex(rule, option));
        let ignored = if field {
            "ignoreFieldNames"
        } else {
            "ignorePropertyNames"
        };
        self.check(rule, ignored, d, re, v);
    }

    fn variables(&self, d: Node, is_final: bool, v: &mut Vec<Violation>) {
        self.check(
            "VariableName",
            "ignoreVariableNames",
            d,
            self.variable(is_final),
            v,
        );
    }

    fn variable(&self, is_final: bool) -> Option<Counted<'_>> {
        let of = |option| self.options.regex("VariableName", option);
        of("finalRegex")
            .filter(|_| is_final)
            .or_else(|| of("regex"))
    }

    /// VariableName for `int a, b` and `String a, b = 'x'`, which the grammar reads as a call
    /// of `int` or `String`. Groovy takes a primitive type or a capital letter for a type.
    fn untold(&self, n: Node, v: &mut Vec<Violation>) {
        let of_type = n.child_by_field_name("receiver").is_some_and(|r| {
            let last = match r.kind() {
                "identifier" => Some(r),
                "field_access" => r.child_by_field_name("field"),
                _ => None,
            };
            last.is_some_and(|l| {
                let name = text(l, self.src);
                name.starts_with(char::is_uppercase) || (l == r && PRIMITIVES.contains(&name))
            })
        });
        if !of_type {
            return;
        }
        let mut c = n.walk();
        let names: Option<Vec<Node>> = n
            .children_by_field_name("argument", &mut c)
            .map(|a| match a.kind() {
                "identifier" => Some(a),
                "assignment_expression" => a
                    .child_by_field_name("left")
                    .filter(|l| l.kind() == "identifier"),
                _ => None,
            })
            .collect();
        if let Some(re) = self.variable(false) {
            for name in names.unwrap_or_default() {
                self.name("VariableName", "ignoreVariableNames", name, re, v);
            }
        }
    }

    fn of_type(&self, rule: &'static str, d: Node, full: &str, v: &mut Vec<Violation>) {
        if let Some(re) = self.options.regex(rule, "regex")
            && !re.matches(full)
            && let Some(n) = d.child_by_field_name("name")
        {
            v.push(at(n, rule, mismatch(full, re)));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::lint::options::tests::{found, lines};

    /// The names `rule` reports in `src` under `to`.
    fn names(src: &str, rule: &str, to: &str) -> Vec<String> {
        let all = found("/w/Run.groovy", src, rule, to);
        all.into_iter()
            .map(|(_, m)| {
                m["the name ".len()..]
                    .split(" doesn't match")
                    .next()
                    .unwrap()
                    .into()
            })
            .collect()
    }

    #[test]
    fn types() {
        let src = "class foo {\n  class Bar_1 { }\n  static abstract class Good { }\n}\nenum colour { RED }\ninterface iFace { }\n@interface anno { }\ntrait tr { }\nabstract class Abs { }\nclass Outer { interface In { }\n  def x = new Object() { class inner { } } }\nclass $D { }\nclass Under_Score { }\nrecord rec(int a) { }\n";
        assert_eq!(
            names(src, "ClassName", "true"),
            [
                "foo",
                "foo$Bar_1",
                "foo$Good",
                "colour",
                "iFace",
                "anno",
                "tr",
                "Outer$inner",
                "$D",
                "rec"
            ]
        );
        assert_eq!(
            names(src, "InterfaceName", "{ regex = '.*[$]I.*' }"),
            ["iFace", "anno"]
        );
        assert_eq!(
            names(src, "AbstractClassName", r"{ regex = '.*\bAbstract.*' }"),
            ["foo$Good", "Abs"]
        );
        for rule in ["InterfaceName", "AbstractClassName"] {
            assert!(names(src, rule, "true").is_empty(), "{rule} needs a regex");
        }
        // a script's own class, and an anonymous one, have no name to check
        assert!(names("println 1\nnew A() { }\n", "ClassName", "true").is_empty());
    }

    #[test]
    fn fields_and_properties() {
        let src = "class A {
  static def X = 1
  def Y_a = 2
  final int Z_b = 3
  static final int lowSF = 4
  static final int UP_SF = 4
  public int P_a
  private static P_b
  protected final P_c = 1
  private static final p_d = 1
  private static final long serialVersionUID = 1
  static P_e, P_f = 2
  @groovy.transform.PackageScope int P_g
  private int fine, notFine_
  def m() { def L_ocal = new B() { int A_n; private int A_p } }
}
enum E { red, GREEN, lower { int V_x }
  int F_a; private int F_b }
interface I { int lowC = 1; int UPC = 2 }
record R(int A_b, String c) { }
trait T { int F_c; private int F_d }
@Field int S_f = 1
@Field private int S_g = 1
";
        assert_eq!(
            names(src, "PropertyName", "true"),
            [
                "X", "Y_a", "Z_b", "lowSF", "P_e", "P_f", "P_g", "A_n", "V_x", "F_a", "A_b", "F_c"
            ]
        );
        assert_eq!(
            names(src, "FieldName", "true"),
            [
                "P_a", "P_b", "P_c", "p_d", "notFine_", "A_p", "red", "lower", "F_b", "lowC", "F_d"
            ]
        );
        // the most exact pattern that is set counts
        let to = "{ regex = '.*', finalRegex = 'f.*', staticRegex = 's.*', staticFinalRegex = 'sf.*', privateStaticFinalRegex = 'psf.*', ignoreFieldNames = \"p_d,*UID\" }";
        assert_eq!(
            names(src, "FieldName", to),
            ["P_b", "P_c", "red", "GREEN", "lower", "lowC", "UPC"]
        );
        // an empty one is as good as none
        assert_eq!(
            names(
                src,
                "PropertyName",
                "{ staticFinalRegex = '', ignorePropertyNames = '?_*' }"
            ),
            ["X", "UP_SF"]
        );
    }

    #[test]
    fn methods() {
        let src = "class A {
  A() { }
  A(int x) { }
  static Meth() { }
  private Other() { }
  def \"a sentence\"() { }
  void Void() { }
  def fine_one() { Call() }
  class B { B() { }; private A() { } }
  def x = new A() { void An() { } }
}
interface I { void In() }
def Script() { }
";
        assert_eq!(
            names(src, "MethodName", "true"),
            [
                "Meth",
                "Other",
                "a sentence",
                "Void",
                "A",
                "An",
                "In",
                "Script"
            ]
        );
        assert_eq!(
            names(
                src,
                "MethodName",
                "{ regex = '[A-Z].*', ignoreMethodNames = 'fine*' }"
            ),
            ["a sentence"]
        );
        let spec = "{ doNotApplyToClassNames = 'A' }";
        assert_eq!(names(src, "MethodName", spec), ["A", "In", "Script"]);
    }

    #[test]
    fn parameters() {
        let src = "class A {
  A(int O_p) { }
  def m(int A_b, String b_c = '', Object... C_d) { f { E_f, int g_h -> }; f { it }; f { -> } }
  def n = (L_m) -> 1
  def o = L_n -> 1
  def p() { try { } catch (Exception E_x) { }; for (K_l in []) { } }
}
";
        assert_eq!(
            names(src, "ParameterName", "true"),
            ["O_p", "A_b", "b_c", "C_d", "E_f", "g_h", "L_m", "L_n"]
        );
        assert_eq!(
            names(src, "ParameterName", "{ ignoreParameterNames = '?_?' }"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn variables() {
        let src = "import groovy.transform.Field
@Field int F_x = 1
@Field final static int f_y = 1
def V_x = 1
int V_y = 2, V_z
final V_f = 1
def (V_a, int V_b) = [1, 2]
V_free = 1
for (int I_i = 0; I_i < 2; I_i++) { }
for (I_j in 1..2) { }
try (def R_s = f()) { } catch (E_x) { }
def _ = 1
class A { int P; def m() {
  int n_a, n_b
  String n_e, n_f = 'a'
  call n_g, n_h
  Call n_i, 1
  a.b.Type n_j
  final (F_a, F_b) = [1, 2]
} }
";
        let all = [
            "V_x", "V_y", "V_z", "V_f", "V_a", "V_b", "I_i", "R_s", "_", "n_a", "n_b", "n_e",
            "n_f", "n_j", "F_a", "F_b",
        ];
        assert_eq!(names(src, "VariableName", "true"), all);
        assert_eq!(
            names(
                src,
                "VariableName",
                "{ finalRegex = 'F.*', ignoreVariableNames = 'V_?,n_?' }"
            ),
            ["I_i", "R_s", "_"]
        );
    }

    #[test]
    fn packages() {
        let ok = "package a.b1.c\nclass A { }\nclass B { }\n";
        assert!(lines("A.groovy", ok, "PackageName", "true").is_empty());
        let bad = "// x\npackage a . B\nclass A { }\nclass B { }\n";
        assert_eq!(names(bad, "PackageName", "true"), ["a.B"]);
        // a missing one only when asked, and once
        let none = "// x\nimport a.B\nclass A { }\nclass C { }\n";
        assert!(lines("A.groovy", none, "PackageName", "true").is_empty());
        let required = "{ packageNameRequired = true }";
        assert_eq!(lines("A.groovy", none, "PackageName", required), [2]);
        for empty in ["", "// x\n"] {
            assert!(lines("A.groovy", empty, "PackageName", required).is_empty());
        }

        let rule = "PackageNameMatchesFilePath";
        let at = |path: &str, package: &str, to: &str| {
            let src = format!("package {package}\nclass A {{ }}\n");
            !lines(path, &src, rule, to).is_empty()
        };
        let group = "{ groupId = 'org.x' }";
        for (path, package, reported) in [
            ("/w/src/org/x/a/A.groovy", "org.x.a", false),
            ("/w/src/org/x/A.groovy", "org.x", false),
            // a project directory named like the group
            ("/w/org.x/src/org/x/a/A.groovy", "org.x.a", false),
            ("/w/src/org/x/b/A.groovy", "org.x.a", true),
            ("/w/src/org/x/A.groovy", "org.x.a", true),
            ("/w/src/org/x/a/A.groovy", "org.x", true),
            ("/w/src/A.groovy", "org.x.a", true),
            ("/w/src/org/x/a/A.groovy", "com.x.a", true),
        ] {
            assert_eq!(at(path, package, group), reported, "{path} {package}");
            assert!(!at(path, package, "true"), "needs a group");
        }
        assert!(!at("", "org.x", group), "standard input has no path");
        assert!(lines("/w/A.groovy", "class A { }\n", rule, group).is_empty());
    }

    #[test]
    fn a_report_does_not_grow_with_the_name_or_the_pattern() {
        let long = "É".repeat(20_000);
        let to = format!("{{ regex = '{}' }}", "a".repeat(500));
        let group = format!("{{ groupId = '{}' }}", "a.".repeat(140));
        // deep in classes with long names, of which each name is made up
        let deep = format!("class {long} {{ ").repeat(20) + &"} ".repeat(20);
        for (rule, src, to) in [
            ("VariableName", format!("def {long} = 1\n"), &to),
            ("MethodName", format!("def \"{long}\"() {{ }}\n"), &to),
            ("PropertyName", format!("class A {{ def {long} }}\n"), &to),
            ("PackageName", format!("package {long}\n"), &to),
            (
                "PackageNameMatchesFilePath",
                format!("package {long}\n"),
                &group,
            ),
            ("ClassName", deep, &to),
        ] {
            let found = found("/w/A.groovy", &src, rule, to);
            assert!(!found.is_empty(), "{rule}");
            for (_, m) in found {
                assert!(m.chars().count() < 250, "{rule}: {}", m.len());
                assert!(m.contains("..."), "{rule}: {m}");
            }
        }
    }

    #[test]
    fn names_are_checked_in_linear_time() {
        let all = "[lint]\nextends = []\nClassName = true\nFieldName = true\nMethodName = true\nParameterName = true\nPropertyName = true\nVariableName = true\nPackageName = true\n";
        let cfg = crate::config::Config::parse(all).unwrap();
        let run = |src: String| {
            let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
            let vs = crate::lint::lint_opt_in(std::path::Path::new("A.groovy"), &src, None, &cx);
            std::hint::black_box(vs.expect("parses"));
        };
        let members = "def A_b = 1; private C_d; def E(F_g) { int H_i = 1 }; ";
        crate::scaling::assert_scales_up_to(
            "one line",
            |n| run(format!("class A {{ {} }}\n", members.repeat(n))),
            250,
            8_000,
            4,
            8,
        );
        // a class in a class, each with a long name
        let long = "a".repeat(200);
        crate::scaling::assert_scales_up_to(
            "nested classes",
            |n| run(format!("class {long} {{ ").repeat(n) + &"} ".repeat(n)),
            100,
            800,
            4,
            8,
        );
    }
}
