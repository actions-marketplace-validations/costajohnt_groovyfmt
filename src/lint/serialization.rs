//! CodeNarc's `serialization` rules: the members Java serialization finds by name, which do
//! nothing when they are declared any other way.

use super::ast::{Head, has_modifier, params};
use super::themes::{Cx, members, name_of, type_name};
use super::unused::declarators;
use super::{Rule, Violation, at, quoted};
use std::cell::OnceCell;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Serialization (src/lint/serialization.rs)
    Rule {
        name: "EnumCustomSerializationIgnored",
        default: true,
        description: "an enum that declares `serialVersionUID`, `serialPersistentFields`, a private `writeObject` or `writeReplace`",
        why: "Java writes an enum constant as its name and nothing else, and never looks at these members.",
        bad: "enum Color {\n    RED, GREEN\n    private static final long serialVersionUID = 1L\n}",
        good: "enum Color {\n    RED, GREEN\n}",
        fixable: false,
    },
    Rule {
        name: "SerialPersistentFields",
        default: true,
        description: "a `serialPersistentFields` of a Serializable class that isn't `static` and `final`, isn't private or has another type than `ObjectStreamField[]`, or a misspelled one",
        why: "Java ignores the field unless it is declared exactly so, and then writes every field of the class.",
        bad: "class User implements Serializable {\n    ObjectStreamField[] serialPersistentFields = [new ObjectStreamField('name', String)]\n}",
        good: "class User implements Serializable {\n    private static final ObjectStreamField[] serialPersistentFields = [new ObjectStreamField('name', String)]\n}",
        fixable: false,
    },
    Rule {
        name: "SerialVersionUID",
        default: true,
        description: "a `serialVersionUID` that isn't `static` and `final`, or not of a whole number type, in a class that implements or extends something",
        why: "Java ignores the field unless it is declared so, and works out a version of its own from the class's fields and methods: once those change, objects saved before no longer load.",
        bad: "class User implements Serializable {\n    private final long serialVersionUID = 1L\n}",
        good: "class User implements Serializable {\n    private static final long serialVersionUID = 1L\n}",
        fixable: false,
    },
    Rule {
        name: "SerializableClassMustDefineSerialVersionUID",
        default: false,
        description: "a class that implements `Serializable` and has no `serialVersionUID`",
        why: "Without one, Java works out a version from the class's fields and methods: once those change, objects saved before no longer load. It only matters when saved objects outlive a release, so the rule is off by default.",
        bad: "class User implements Serializable {\n    String name\n}",
        good: "class User implements Serializable {\n    private static final long serialVersionUID = 1L\n    String name\n}",
        fixable: false,
    },
];

/// SerializableClassMustDefineSerialVersionUID, on a class.
pub(super) fn class(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let defined = || {
        members(n).into_iter().any(|m| {
            m.kind() == "field_declaration"
                && declarators(cx.src, m)
                    .iter()
                    .any(|(name, _)| *name == "serialVersionUID")
        })
    };
    if cx.is_serializable(n) && !defined() {
        v.push(at(
            n.child_by_field_name("name").unwrap_or(n),
            "SerializableClassMustDefineSerialVersionUID",
            format!(
                "{} is Serializable without a serialVersionUID, so a new field or method can make saved objects unreadable",
                quoted(name_of(cx.src, n))),
        ));
    }
}

/// The rules on a field's name. SerialVersionUID: Java finds the field whatever its access,
/// and Groovy makes one without a modifier private, so unlike CodeNarc groovyfmt doesn't
/// ask for `private`. Java reads an `int` or a `short` as well as a `long`, but not a `Long`.
pub(super) fn field(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    // asked once for all the names of the declaration
    let (head, of_type) = (OnceCell::new(), OnceCell::new());
    let head = || head.get_or_init(|| Head::new(cx.src, n));
    let of_type = || {
        of_type.get_or_init(|| {
            n.child_by_field_name("type")
                .map_or_else(String::new, |t| type_name(cx.src, t))
        })
    };
    for (name, id) in declarators(cx.src, n) {
        if !name.to_ascii_lowercase().starts_with("serial") {
            continue;
        }
        let Some(class) = cx.class() else { return };
        let has = |m| head().has(m);
        let t = of_type();
        if class.kind() == "enum_declaration" {
            if matches!(name, "serialVersionUID" | "serialPersistentFields") {
                v.push(ignored_in_enum(id, name));
            }
        } else if name == "serialVersionUID" {
            // the fields of an interface are static and final; and a class without a parent
            // isn't Serializable
            let of_class = cx.head(class);
            if class.kind() != "class_declaration"
                || !(of_class.has("superclass") || of_class.has("super_interfaces"))
            {
                continue;
            }
            let number = matches!(t.as_str(), "long" | "int" | "short" | "byte" | "char");
            let missing: Vec<&str> = [
                (!has("static"), "static"),
                (!has("final"), "final"),
                (!number, "long"),
            ]
            .into_iter()
            .filter_map(|(no, what)| no.then_some(what))
            .collect();
            if !missing.is_empty() {
                v.push(at(
                    id,
                    "SerialVersionUID",
                    format!(
                        "Java ignores a serialVersionUID that isn't {}",
                        missing.join(" and ")
                    ),
                ));
            }
        } else if name.eq_ignore_ascii_case("serialPersistentFields") && cx.is_serializable(class) {
            // Groovy makes the field private when nothing says otherwise, and Java looks at
            // the value, not at the type
            let right = name == "serialPersistentFields"
                && has("static")
                && has("final")
                && !["public", "protected"].into_iter().any(has)
                && !head().annotations.contains("PackageScope")
                && matches!(
                    t.as_str(),
                    "" | "def" | "Object" | "ObjectStreamField[]" | "java.io.ObjectStreamField[]"
                );
            if !right {
                v.push(at(
                    id,
                    "SerialPersistentFields",
                    "Java ignores this unless it is a private static final ObjectStreamField[] named serialPersistentFields".into(),
                ));
            }
        }
    }
}

fn ignored_in_enum(n: Node, name: &str) -> Violation {
    at(
        n,
        "EnumCustomSerializationIgnored",
        format!(
            "Java ignores {name} in an enum, which it writes as the constant's name",
            name = quoted(name)
        ),
    )
}

/// EnumCustomSerializationIgnored, on a method.
pub(super) fn method(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let name = name_of(cx.src, n);
    let hit = match name {
        "writeReplace" => params(n).is_empty(),
        // Java looks only for a private one, so another is there to be called
        "writeObject" => {
            has_modifier(n, "private")
                && matches!(params(n)[..], [p] if p
            .child_by_field_name("type")
            .is_some_and(|t| cx.is_jdk(&type_name(cx.src, t), "java.io", "ObjectOutputStream")))
        }
        _ => false,
    };
    if hit && cx.class().is_some_and(|c| c.kind() == "enum_declaration") {
        v.push(ignored_in_enum(
            n.child_by_field_name("name").unwrap_or(n),
            name,
        ));
    }
}

#[cfg(test)]
mod tests {
    use crate::lint::themes::tests::lines;

    #[test]
    fn version_uid() {
        let src = "class A {\n  private static final long serialVersionUID = 1L\n}\nclass B {\n  static final long serialVersionUID = 1L\n}\nclass C implements Serializable {\n  private static final serialVersionUID = 1L\n}\nclass D extends Exception {\n  private long serialVersionUID = 1L\n}\nclass E implements X {\n  static final Long serialVersionUID = 1L\n}\n";
        assert_eq!(lines(src, "SerialVersionUID"), vec![8, 11, 14]);
        for src in [
            "class A implements Serializable { static final int serialVersionUID = 1 }",
            "class A implements Serializable { static final short serialVersionUID = 1 }",
            "interface A extends Serializable { long serialVersionUID = 1L }",
            "class A { def serialVersionUID = 3 }",
        ] {
            assert_eq!(lines(src, "SerialVersionUID"), vec![], "{src}");
        }
        let src = "class A implements Serializable { }\nclass B implements java.io.Serializable, C {\n  private static final long serialVersionUID = 1L\n}\nclass D { }\nenum E implements Serializable { X }\ninterface F extends Serializable { }\n";
        assert_eq!(
            lines(src, "SerializableClassMustDefineSerialVersionUID"),
            vec![1]
        );
    }

    #[test]
    fn persistent_fields() {
        let f = |field: &str| {
            let src = format!("class A implements Serializable {{\n  {field}\n}}\n");
            lines(&src, "SerialPersistentFields").len()
        };
        assert_eq!(
            f("private static final ObjectStreamField[] serialPersistentFields = []"),
            0
        );
        assert_eq!(
            f("private static final ObjectStreamField[] serialPersistentfields = []"),
            1
        );
        assert_eq!(
            f("static final ObjectStreamField[] serialPersistentFields = []"),
            0
        );
        assert_eq!(
            f("private static final serialPersistentFields = [] as ObjectStreamField[]"),
            0
        );
        assert_eq!(
            f("public static final ObjectStreamField[] serialPersistentFields = []"),
            1
        );
        assert_eq!(
            f("private final ObjectStreamField[] serialPersistentFields = []"),
            1
        );
        assert_eq!(
            f("private static final String[] serialPersistentFields = []"),
            1
        );
        assert_eq!(
            lines(
                "class A {\n  String serialPersistentFields\n}\n",
                "SerialPersistentFields"
            ),
            vec![]
        );
    }

    #[test]
    fn enums() {
        let src = "enum A {\n  X, Y\n  private static final long serialVersionUID = 1L\n  Object writeReplace() { null }\n  private void writeObject(ObjectOutputStream s) { }\n  void writeObject(ObjectOutputStream s) { }\n  void writeObject(x) { }\n  int serial\n}\nclass B {\n  Object writeReplace() { null }\n}\n";
        assert_eq!(lines(src, "EnumCustomSerializationIgnored"), vec![3, 4, 5]);
    }
}
