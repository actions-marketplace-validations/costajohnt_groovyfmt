//! CodeNarc's JUnitLostTest. The other rules of its `junit` ruleset are left out: the ones
//! on assertions read JUnit 5's message, which comes last, as the value, and the rest are
//! about style.

use super::ast::{annotations, has_modifier, params};
use super::themes::{Cx, members, name_of, named_types};
use super::{Rule, Violation, at};
use crate::text;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Tests (src/lint/junit.rs)
    Rule {
        name: "JUnitLostTest",
        default: true,
        description: "a public `void test...()` without an annotation, in a class that extends nothing and has none either, in a file that imports from `org.junit`",
        why: "JUnit 4 and later run only the methods marked `@Test` or the like, so the test never runs and nothing says so.",
        bad: "import org.junit.Test\n\nclass CartTest {\n    void testTotal() {\n        assert new Cart().total == 0\n    }\n}",
        good: "import org.junit.Test\n\nclass CartTest {\n    @Test\n    void testTotal() {\n        assert new Cart().total == 0\n    }\n}",
        fixable: false,
    },
];

/// JUnitLostTest. CodeNarc looks only at files named `*Test.groovy` and `*Tests.groovy`, and
/// also reports a class that extends another, which may be a JUnit 3 TestCase, one marked
/// `@Ignore`, and a method marked `@RepeatedTest` or the like.
pub(super) fn class(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    if !cx.uses_junit()
        || !named_types(cx.src, n, "superclass").is_empty()
        || !annotations(cx.src, n).is_empty()
    {
        return;
    }
    for m in members(n) {
        let name = name_of(cx.src, m).trim_matches(['\'', '"']);
        if m.kind() == "method_declaration"
            && name.starts_with("test")
            && m.child_by_field_name("return_type")
                .is_some_and(|t| text(t, cx.src) == "void")
            && m.child_by_field_name("body").is_some()
            && params(m).is_empty()
            && annotations(cx.src, m).is_empty()
            && !["private", "protected", "static"]
                .iter()
                .any(|x| has_modifier(m, x))
        {
            v.push(at(
                m.child_by_field_name("name").unwrap_or(m),
                "JUnitLostTest",
                format!("JUnit doesn't run {name}, which isn't marked @Test"),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::lint::themes::tests::lines;

    #[test]
    fn lost_tests() {
        let class = "class A {\n  @Test void testA() { }\n  void testB() { }\n  public void 'test c'() { }\n  def testD() { }\n  void testE(x) { }\n  private void testF() { }\n  static void testG() { }\n  @RepeatedTest(2) void testH() { }\n  void other() { }\n}\n";
        let found = |src: &str| lines(src, "JUnitLostTest");
        assert_eq!(found(&format!("import org.junit.Test\n{class}")), [4, 5]);
        assert_eq!(
            found(&format!("import org.junit.jupiter.api.*\n{class}")),
            [4, 5]
        );
        assert_eq!(
            found(&format!("import static org.junit.Assert.*\n{class}")),
            [4, 5]
        );
        assert_eq!(found(&format!("import org . junit.Test\n{class}")), [4, 5]);
        // no JUnit 4 or later, a class that may be a TestCase, and one that is turned off
        assert_eq!(found(class), []);
        assert_eq!(found(&format!("import junit.framework.*\n{class}")), []);
        let extends = class.replace("class A", "class A extends B");
        assert_eq!(found(&format!("import org.junit.Test\n{extends}")), []);
        assert_eq!(found(&format!("import org.junit.*\n@Ignore {class}")), []);
    }
}
