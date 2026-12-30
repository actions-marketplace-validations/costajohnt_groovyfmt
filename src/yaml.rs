//! A `.groovylintrc.yml` as the JSON value it stands for, so what reads the JSON form reads it
//! too. saphyr-parser reads the YAML, one event at a time; what a hostile file could do with
//! those (nest, or repeat an alias of aliases) is limited here.
//!
//! Plain words become what js-yaml, which npm-groovy-lint reads the file with, makes of them:
//! `off` and `no` are strings.

use crate::json::Value;
use saphyr_parser::{Event, Parser, ScalarStyle, Tag};
use std::collections::{HashMap, HashSet};

/// Deeper than any configuration, and as deep as `json::parse` goes.
const MAX_DEPTH: usize = 64;
/// What the aliases of a file may copy: values and bytes of text together.
const MAX_COPIED: usize = 1 << 20;

/// A list or map that isn't closed yet, with its anchor. A map holds its last key until the
/// value to it is read.
enum Open {
    Arr(Vec<Value>, usize),
    Obj(Vec<(String, Value)>, HashSet<String>, Option<String>, usize),
}

/// The only document of `src`; without one, an empty map.
pub fn parse(src: &str) -> Result<Value, String> {
    let mut parser = Parser::new_from_str(src.strip_prefix('\u{feff}').unwrap_or(src));
    let mut open: Vec<Open> = Vec::new();
    let mut anchors: HashMap<usize, (Value, Size)> = HashMap::new();
    let mut copied = 0;
    let mut document: Option<Value> = None;
    while let Some(event) = parser.next_event() {
        let (event, span) = event.map_err(|e| {
            let at = e.marker();
            format!("line {}: {}", at.line(), e.info())
        })?;
        let err = |what: &str| Err(format!("line {}: {what}", span.start.line()));
        let (value, anchor) = match event {
            Event::DocumentStart(_) if document.is_some() => {
                return err("a second document in the file");
            }
            Event::SequenceStart(anchor, tag) => {
                if tag.is_some_and(|t| !is_core(&t, "seq")) {
                    return err("a tag that isn't one of YAML's own");
                }
                open.push(Open::Arr(Vec::new(), anchor));
                if open.len() > MAX_DEPTH {
                    return err("nesting too deep");
                }
                continue;
            }
            Event::MappingStart(anchor, tag) => {
                if tag.is_some_and(|t| !is_core(&t, "map")) {
                    return err("a tag that isn't one of YAML's own");
                }
                open.push(Open::Obj(Vec::new(), HashSet::new(), None, anchor));
                if open.len() > MAX_DEPTH {
                    return err("nesting too deep");
                }
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => match open.pop() {
                Some(Open::Arr(a, anchor)) => (Value::Arr(a), anchor),
                Some(Open::Obj(m, _, _, anchor)) => (Value::Obj(m), anchor),
                None => return err("a list or map that ends before it starts"),
            },
            Event::Scalar(text, style, anchor, tag) => {
                let Some(v) = scalar(&text, style == ScalarStyle::Plain, tag.as_deref()) else {
                    return err("a value that doesn't fit its tag, or a tag that isn't read");
                };
                (v, anchor)
            }
            Event::Alias(anchor) => {
                let Some((v, size)) = anchors.get(&anchor) else {
                    return err("an alias of something that holds it");
                };
                copied += size.all;
                if copied > MAX_COPIED {
                    return err("its aliases copy too much");
                }
                if open.len() + size.depth > MAX_DEPTH {
                    return err("nesting too deep");
                }
                (v.clone(), 0)
            }
            _ => continue,
        };
        // with what aliases copied into it, no more than MAX_COPIED and the file itself
        if anchor != 0 {
            let size = size(&value);
            copied += size.all;
            if copied > MAX_COPIED + src.len() {
                return err("its anchors hold too much");
            }
            anchors.insert(anchor, (value.clone(), size));
        }
        match open.last_mut() {
            None => document = Some(value),
            Some(Open::Arr(a, _)) => a.push(value),
            Some(Open::Obj(_, keys, key @ None, _)) => {
                let Some(k) = name(value) else {
                    return err("a key that is a list or a map");
                };
                if !keys.insert(k.clone()) {
                    return err("a key that is there twice");
                }
                *key = Some(k);
            }
            Some(Open::Obj(m, _, key, _)) => {
                let key = key.take().unwrap_or_default();
                m.push((key, value));
            }
        }
    }
    Ok(match document {
        None | Some(Value::Null) => Value::Obj(Vec::new()),
        Some(v) => v,
    })
}

/// How much a value takes: the values in it with the bytes of their text, and its depth.
struct Size {
    all: usize,
    depth: usize,
}

/// `v` is no deeper than MAX_DEPTH.
fn size(v: &Value) -> Size {
    let mut of = Size { all: 1, depth: 0 };
    let mut add = |text: usize, v: &Value| {
        let part = size(v);
        of.all += text + part.all;
        of.depth = of.depth.max(1 + part.depth);
    };
    match v {
        Value::Num(s) | Value::Str(s) => of.all += s.len(),
        Value::Arr(a) => a.iter().for_each(|v| add(0, v)),
        Value::Obj(m) => m.iter().for_each(|(k, v)| add(k.len(), v)),
        _ => {}
    }
    of
}

fn is_core(tag: &Tag, name: &str) -> bool {
    tag.is_yaml_core_schema() && tag.suffix == name
}

/// A key as JavaScript has it.
fn name(v: Value) -> Option<String> {
    match v {
        Value::Str(s) | Value::Num(s) => Some(s),
        Value::Bool(b) => Some(b.to_string()),
        Value::Null => Some("null".into()),
        _ => None,
    }
}

/// The value of a scalar: a plain one is null, a boolean or a number where it looks like one.
/// `None` where its tag wants something else.
fn scalar(text: &str, plain: bool, tag: Option<&Tag>) -> Option<Value> {
    let v = match text {
        "" | "~" | "null" | "Null" | "NULL" => Value::Null,
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        _ => number(text).map_or_else(|| Value::Str(text.into()), Value::Num),
    };
    match tag {
        None if plain => Some(v),
        None => Some(Value::Str(text.into())),
        Some(t) if is_core(t, "str") => Some(Value::Str(text.into())),
        Some(t) => {
            let wanted = match &v {
                Value::Null => "null",
                Value::Bool(_) => "bool",
                Value::Num(n) if n.contains(['.', 'e']) => "float",
                Value::Num(_) => "int",
                _ => return None,
            };
            is_core(t, wanted).then_some(v)
        }
    }
}

/// The JSON number that a plain word stands for in YAML 1.2.
fn number(text: &str) -> Option<String> {
    for (prefix, radix) in [("0x", 16), ("0o", 8)] {
        if let Some(digits) = text.strip_prefix(prefix) {
            let ok = !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
            return ok
                .then(|| u64::from_str_radix(digits, radix).ok())?
                .map(|n| n.to_string());
        }
    }
    let (sign, digits) = match text.as_bytes().first()? {
        b'-' => ("-", &text[1..]),
        b'+' => ("", &text[1..]),
        _ => ("", text),
    };
    let (mantissa, exponent) = match digits.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (digits, None),
    };
    let (whole, part) = match mantissa.split_once('.') {
        Some((w, p)) => (w, Some(p)),
        None => (mantissa, None),
    };
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let part = part.unwrap_or("");
    if (whole.is_empty() && part.is_empty()) || !all_digits(whole) || !all_digits(part) {
        return None;
    }
    let mut n = format!("{sign}{}", whole.trim_start_matches('0'));
    if n.len() == sign.len() {
        n.push('0');
    }
    let part = part.trim_end_matches('0');
    if !part.is_empty() {
        n += &format!(".{part}");
    }
    if let Some(e) = exponent {
        let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
        if digits.is_empty() || !all_digits(digits) {
            return None;
        }
        n += &format!("e{e}");
        // too large for JavaScript too, which has the text then
        if n.parse::<f64>().is_ok_and(f64::is_infinite) {
            return None;
        }
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(src: &str) -> String {
        parse(src).map_or_else(|e| format!("error: {e}"), |v| crate::json::write(&v))
    }

    #[test]
    fn a_configuration() {
        let src = "# ours\nextends: [recommended, 'tests']\nrules:\n  # on\n  basic.DeadCode: off\n  LineLength:\n    length: 120\n    severity: \"info\"\n  UnusedVariable: { ignoreVariableNames: \"a,b\", enabled: false }\n  NoDef: error # why\n  Names:\n  - a\n  - b\n";
        assert_eq!(
            json(src),
            r#"{"extends":["recommended","tests"],"rules":{"basic.DeadCode":"off","LineLength":{"length":120,"severity":"info"},"UnusedVariable":{"ignoreVariableNames":"a,b","enabled":false},"NoDef":"error","Names":["a","b"]}}"#
        );
        for none in ["", "# nothing\n", "---\n", "~\n", "\u{feff}"] {
            assert_eq!(json(none), "{}", "{none:?}");
        }
        assert_eq!(json("\u{feff}a: 1\r\nb: 2\r\n"), r#"{"a":1,"b":2}"#);
    }

    #[test]
    fn words_as_js_yaml_reads_them() {
        for (word, value) in [
            ("off", "\"off\""),
            ("yes", "\"yes\""),
            ("true", "true"),
            ("FALSE", "false"),
            ("~", "null"),
            ("", "null"),
            ("'5'", "\"5\""),
            ("\"\\u0041\\\\s\"", "\"A\\\\s\""),
            ("'\\s'", "\"\\\\s\""),
            ("007", "7"),
            ("+5", "5"),
            ("-0", "-0"),
            ("0x1F", "31"),
            ("0o17", "15"),
            ("1_000", "\"1_000\""),
            ("1.50", "1.5"),
            (".5", "0.5"),
            ("1e3", "1e3"),
            ("1e999", "\"1e999\""),
            ("1.2.3", "\"1.2.3\""),
            ("-", "\"error"),
            ("!!str 5", "\"5\""),
            ("!!int '5'", "5"),
            ("|\n  a\n  b", "\"a\\nb\\n\""),
            (">-\n  a\n  b", "\"a b\""),
        ] {
            let got = json(&format!("x: {word}\n"));
            match value {
                "\"error" => assert!(got.starts_with("error"), "{word}: {got}"),
                _ => assert_eq!(got, format!("{{\"x\":{value}}}"), "{word}"),
            }
        }
    }

    #[test]
    fn anchors() {
        assert_eq!(
            json("a: &x {b: 1}\nc: *x\nd: [&y z, *y]\n"),
            r#"{"a":{"b":1},"c":{"b":1},"d":["z","z"]}"#
        );
        assert!(json("a: &x [*x]\n").contains("an alias of something that holds it"));
        assert!(json("a: *x\n").starts_with("error"));
    }

    #[test]
    fn what_is_not_read_is_an_error_with_its_line() {
        for (src, why) in [
            ("a: 1\na: 2\n", "line 2: a key that is there twice"),
            ("a: 1\n---\nb: 2\n", "line 2: a second document"),
            ("a: !mine 1\n", "line 1: a value that doesn't fit its tag"),
            ("a: !!int x\n", "line 1: a value that doesn't fit its tag"),
            ("a: !mine [1]\n", "line 1: a tag"),
            ("a: !mine {b: 1}\n", "line 1: a tag"),
            ("? [a]\n: 1\n", "line 1: a key that is a list or a map"),
            ("a: [1\n", "line"),
            ("a: b: c\n", "line 1"),
            ("a: 'x\n", "line"),
        ] {
            let got = json(src);
            assert!(
                got.contains(why) && got.starts_with("error"),
                "{src:?}: {got}"
            );
        }
    }

    #[test]
    fn hostile_files_are_errors_in_time() {
        for deep in [
            "[".repeat(100_000),
            "- ".repeat(100_000),
            (0..5_000).map(|i| " ".repeat(i) + "a:\n").collect(),
            "{a: ".repeat(10_000),
        ] {
            assert!(json(&deep).starts_with("error"), "{}", &deep[..20]);
        }
        // a list of ten aliases of a list of ten aliases ...
        let mut bomb = "a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n".to_string();
        for i in 1..20 {
            let row = vec![format!("*a{}", i - 1); 10].join(", ");
            bomb += &format!("a{i}: &a{i} [{row}]\n");
        }
        assert!(json(&bomb).contains("too much"), "{}", json(&bomb));
        // anchors in anchors
        let nested: String = (0..60).map(|i| format!("&b{i} [")).collect();
        let nested = format!("{nested}{}{}", "x, ".repeat(50_000), "]".repeat(60));
        assert!(json(&nested).contains("too much"));
        // each alias one deeper than the last
        let chain: String = (1..100)
            .map(|i| format!("a{i}: &a{i} [*a{}]\n", i - 1))
            .collect();
        assert!(json(&format!("a0: &a0 1\n{chain}")).contains("too deep"));
    }

    #[test]
    fn reading_is_linear() {
        use crate::scaling::assert_scales_up_to;
        let of = |f: fn(usize) -> String| move |n: usize| drop(json(&f(n)));
        type Of = fn(usize) -> String;
        let rows: [(&str, Of); 6] = [
            ("rules", |n| {
                (0..n).map(|i| format!("r{i}: {{a: 1}}\n")).collect()
            }),
            ("a list", |n| "- a\n".repeat(n)),
            ("a flow list", |n| format!("[{}]", "a, ".repeat(n))),
            ("a string", |n| format!("a: \"{}\"\n", "x\\n ".repeat(n))),
            ("a block", |n| format!("a: |\n{}", "  x\n".repeat(n))),
            ("comments and spaces", |n| "#  x\n \n".repeat(n)),
        ];
        for (what, f) in rows {
            assert_scales_up_to(what, of(f), 1_000, 100_000, 4, 8);
        }
    }
}
