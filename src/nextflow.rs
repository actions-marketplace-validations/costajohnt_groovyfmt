//! Nextflow's typed syntax: a type written after a name, `reads: Path?`, which isn't Groovy.
//!
//! A `.nf` file that doesn't parse as Groovy is parsed again with these types blanked out by as
//! many spaces, so each node is where it is in the file. The rules still read the file's own
//! text. A file that parses as Groovy is never touched, but for one (`ternary`), and neither is
//! one of another name.

use crate::kind;
use crate::lint::Violation;
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use tree_sitter::{Node, Tree};

/// Whether the file at `path` is a Nextflow script by its name.
pub fn is_script(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "nf")
}

/// The types blanked out of a file before it was parsed, in order: none in most files.
#[derive(Debug, Default)]
pub struct Types(Vec<Type>);

#[derive(Debug, PartialEq)]
struct Type {
    /// From the `:` or the `->` to the end of the type.
    range: Range<usize>,
    /// Where the name starts that has it: of a variable, a parameter or a function.
    name: usize,
}

/// The tree of `src`, the text of the file at `path`, and the types it was read without.
pub fn parse(path: &Path, src: &str) -> (Tree, Types) {
    if is_script(path) {
        parse_script(src)
    } else {
        (crate::parse(src), Types::default())
    }
}

/// `parse`, for the text of a `.nf` file.
pub fn parse_script(src: &str) -> (Tree, Types) {
    let tree = crate::parse(src);
    // a file with thousands of types may be too much work before they are blanked, and not after
    let groovy = !tree.root_node().has_error();
    if groovy && !ternary(&tree, src) {
        return (tree, Types::default());
    }
    let types = Types(types(src));
    if types.0.is_empty() {
        return (tree, types);
    }
    let typed = crate::parse(&types.blanked(src));
    if groovy && typed.root_node().has_error() {
        return (tree, Types::default());
    }
    // Text of a string or a comment taken for a type would be read, and then reported on, as
    // something it isn't.
    if !typed.root_node().has_error() && !types.between_tokens(&typed) {
        return (tree, Types::default());
    }
    (typed, types)
}

/// The labels that start a section of a process.
const SECTIONS: &[&str] = &[
    "exec", "input", "output", "script", "shell", "stage", "stub", "topic", "when",
];

/// Whether a type and the label below it are read as a ternary: `index: Path?`, then `script:`
/// and an expression.
fn ternary(tree: &Tree, src: &str) -> bool {
    let mut found = false;
    crate::preorder(tree.root_node(), |n| {
        if n.kind() == "ternary_expression"
            && let Some(c) = n.child_by_field_name("condition")
            && let Some(l) = n.child_by_field_name("consequence")
        {
            found |= c.end_position().row < l.start_position().row
                && SECTIONS.contains(&crate::text(l, src));
        }
        !found
    });
    found
}

/// The statements and comments of `block`, in order, and each one below a label after the
/// statement with the label, which holds it.
pub fn statements<'t>(block: Node<'t>) -> Vec<Node<'t>> {
    let mut out = Vec::new();
    let mut c = block.walk();
    for n in block.named_children(&mut c) {
        out.push(n);
        let mut n = n;
        while n.kind() == "labeled_statement" {
            let mut c = n.walk();
            out.extend(n.named_children(&mut c).skip(1)); // the label
            match n.child_by_field_name("statement") {
                Some(s) => n = s,
                None => break,
            }
        }
    }
    out
}

impl Types {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn blanked(&self, src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        for t in &self.0 {
            out.push_str(&src[out.len()..t.range.start]);
            out.extend(std::iter::repeat_n(' ', t.range.len()));
        }
        out.push_str(&src[out.len()..]);
        out
    }

    /// Whether every type is in the space between two tokens of `tree`.
    fn between_tokens(&self, tree: &Tree) -> bool {
        let mut at = crate::Locator::new(tree.root_node());
        self.0.iter().all(|t| {
            at.at(t.range.start)
                .next()
                .is_none_or(|n| n.child_count() > 0 && !kind::is(n, kind::STRING | kind::COMMENT))
        })
    }

    /// Takes out what the rules say only because they don't see the types: that a name has
    /// none, that an import used in one is unused, and any fix that would change one.
    pub fn correct(&self, src: &str, vs: &mut Vec<Violation>) {
        if self.is_empty() {
            return;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let names: HashSet<&str> = self
            .0
            .iter()
            .flat_map(|t| src[t.range.clone()].split(|c| !word(c)))
            .collect();
        let typed: HashSet<usize> = self.0.iter().map(|t| t.name).collect();
        vs.retain(|v| match v.rule {
            "UnusedImport" => {
                let import = src.get(v.span.clone()).unwrap_or("");
                let name = import.trim_end_matches(|c| !word(c)).rsplit(|c| !word(c));
                !name.take(1).any(|n| names.contains(n))
            }
            // They report the name. `emit: reads: Path = reads` declares an output, and assigns
            // nothing to itself.
            "FieldTypeRequired"
            | "MethodParameterTypeRequired"
            | "MethodReturnTypeRequired"
            | "NoDef"
            | "NoScriptBindings"
            | "UnnecessarySelfAssignment"
            | "VariableTypeRequired" => !typed.contains(&v.span.start),
            _ => true,
        });
        for v in vs {
            v.fix = v.fix.take().filter(|e| {
                let from = self.0.partition_point(|t| t.range.end < e.range.start);
                self.0.get(from).is_none_or(|t| t.range.start > e.range.end)
            });
        }
    }
}

/// The rows, from 0, of each `script:`, `shell:` and `stub:` section, from the one with the
/// label to the one before the next section or the `}`, which formatting leaves as they are: the
/// text of a script is laid out along with the code around it.
pub fn sections(tree: &Tree, src: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    crate::preorder(tree.root_node(), |n| {
        if n.kind() != "closure" {
            return true;
        }
        let mut from = None;
        let mut end = |from: &mut Option<usize>, row: usize| {
            out.extend(from.take().map(|from| from..row.max(from + 1)));
        };
        for k in statements(n) {
            let label = k.child_by_field_name("label");
            let label = label.filter(|_| k.kind() == "labeled_statement");
            let label = label.map(|l| crate::text(l, src));
            if let Some(label) = label.filter(|l| SECTIONS.contains(l)) {
                let row = k.start_position().row;
                end(&mut from, row);
                from = matches!(label, "script" | "shell" | "stub").then_some(row);
            }
        }
        end(&mut from, n.end_position().row);
        true
    });
    // those of closures on one line, or in a section
    out.sort_unstable_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    let mut end = 0;
    out.retain(|r| {
        let apart = r.start >= end;
        end = end.max(r.end);
        apart
    });
    out
}

/// Whether formatting `src` as `out` kept what the trees don't show: each `sections` to the last
/// byte, but for the indent of its label, and with types (`typed`) every line but for its indent
/// and the whitespace at its end.
pub fn kept((src, tree): (&str, &Tree), (out, out_tree): (&str, &Tree), typed: bool) -> bool {
    let of = |text, tree| {
        let lines: Vec<&str> = str::split_inclusive(text, '\n').collect();
        let mut kept = Vec::new();
        for r in sections(tree, text) {
            kept.push(lines[r.start].trim_start());
            kept.extend(&lines[r.start + 1..r.end]);
        }
        kept
    };
    let lines = |s| str::lines(s).map(str::trim).filter(|l| !l.is_empty());
    of(src, tree) == of(out, out_tree) && (!typed || lines(src).eq(lines(out)))
}

/// What a bracket holds, or a string whose `${` is open.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    /// `{`: statements.
    Block,
    /// The parameters of a function, or names declared together: `def f(` and `def (`. With
    /// where the word before the `(` starts.
    Params(usize),
    /// `catch (`
    Catch,
    /// A process's input of several parts: `record(` and `tuple(`. `name: Type` in it is a
    /// named argument to Groovy, so only a type that isn't Groovy is blanked.
    Parts,
    Other,
    /// `"${`, and whether the string has three quotes.
    Text(bool),
}

/// The last token before a place, as far as it decides what the next one is.
#[derive(Clone, Copy, PartialEq)]
enum Last<'a> {
    /// A name or a keyword, whether a statement starts with it, and its place.
    Word(&'a str, bool, usize),
    /// Another end of an expression.
    Value,
    Dot,
    /// `(` or `,`
    Item,
    /// An operator, or the start of the file.
    Operator,
}

/// The types of `src` in the places where Nextflow has them and Groovy doesn't read them:
/// - `name: Type?`, `name: Type<..>`, `name: Type = value` and `name: Type { .. }` as a statement
/// - `def name: Type`
/// - `name: Type` in the parameters of a function or a closure, and in a `catch`
/// - `name: Type?` and `name: Type<..>` in a statement `record(..)` or `tuple(..)`
/// - `def name(..) -> Type {`
///
/// Each byte is looked at a bounded number of times.
fn types(src: &str) -> Vec<Type> {
    let s = Text(src.as_bytes());
    let mut out = Vec::new();
    let mut open = Vec::new();
    let mut last = Last::Operator;
    let mut starts = true; // a statement can start here
    let mut head = false; // since a `def`, only what can be before a function's `(`
    let mut slashy = Slashy::default();
    let mut i = s.shebang();
    while let Some(&b) = s.0.get(i) {
        let word = s.word(i);
        if !word.is_empty() && !(b == b'$' && s.at(i + 1) == b'/') {
            let end = i + word.len();
            let word = &src[i..end];
            let (after, before) = (s.blanks(end), last);
            last = Last::Word(word, starts, i);
            if b.is_ascii_digit() || before == Last::Dot {
                (last, starts, i) = (Last::Value, false, end);
                continue;
            }
            let ty = (s.at(after) == b':' && s.at(after + 1) != b':')
                .then(|| s.ty(s.blanks(after + 1), open.last() == Some(&Open::Catch)))
                .flatten();
            let typed = ty.is_some_and(|(to, plain)| {
                if matches!(before, Last::Word("def", ..)) {
                    return true;
                }
                let next = s.blanks(to);
                let value = s.at(next) == b'=' && !matches!(s.at(next + 1), b'=' | b'~');
                match open.last() {
                    _ if starts => value || s.at(next) == b'{' || !plain && s.line_ends(next),
                    Some(Open::Params(_) | Open::Catch) if before == Last::Item => {
                        value || matches!(s.at(s.space(to)), b',' | b')')
                    }
                    Some(Open::Parts) if before == Last::Item => {
                        !plain && matches!(s.at(s.space(to)), b',' | b')')
                    }
                    _ => false,
                }
            });
            head = word == "def" || head && !typed;
            if let Some((to, _)) = ty.filter(|_| typed) {
                out.push(Type {
                    range: after..to,
                    name: i,
                });
                (last, starts, i) = (Last::Value, false, to);
            } else if starts && s.at(after) == b':' {
                // a label
                (last, i) = (Last::Operator, after + 1);
            } else {
                (starts, i) = (false, end);
            }
            continue;
        }
        i += 1;
        match b {
            b'\n' => {
                let within = matches!(open.last(), None | Some(Open::Block));
                let goes_on = matches!(last, Last::Operator | Last::Item | Last::Dot);
                starts = within && (starts || !goes_on);
                head &= !starts;
                continue;
            }
            _ if b.is_ascii_whitespace() => continue,
            b'\\' => {
                // a line that goes on after its end
                i += usize::from(s.at(i) == b'\r');
                i += usize::from(s.at(i) == b'\n');
                continue;
            }
            b'/' if matches!(s.at(i), b'/' | b'*') => {
                i = s.comment(i - 1);
                continue;
            }
            b'(' => {
                open.push(match last {
                    Last::Word("catch", ..) => Open::Catch,
                    Last::Word("record" | "tuple", true, _) => Open::Parts,
                    Last::Word(_, _, at) if head => Open::Params(at),
                    _ => Open::Other,
                });
                (last, starts, head) = (Last::Item, false, false);
                continue;
            }
            b')' => {
                let closed = open.pop_if(|o| !matches!(o, Open::Block | Open::Text(_)));
                let arrow = s.blanks(i);
                if let Some(Open::Params(name)) = closed
                    && s.0[arrow..].starts_with(b"->")
                    && let Some((to, _)) = s.ty(s.blanks(arrow + 2), false)
                    && s.at(s.space(to)) == b'{'
                {
                    out.push(Type {
                        range: arrow..to,
                        name,
                    });
                    i = to;
                }
                last = Last::Value;
            }
            b'{' => {
                open.push(Open::Block);
                if let Some(body) = s.closure_parameters(i, &mut out) {
                    i = body;
                }
                (last, starts, head) = (Last::Operator, true, false);
                continue;
            }
            b'}' => {
                last = Last::Value;
                match open.last() {
                    Some(Open::Block) => drop(open.pop()),
                    Some(&Open::Text(three)) => {
                        open.pop();
                        i = s.string(i, three, &mut open);
                        last = in_text(&open, &s, i);
                    }
                    _ => {}
                }
            }
            b'[' => {
                open.push(Open::Other);
                last = Last::Operator;
            }
            b']' => {
                open.pop_if(|o| *o == Open::Other);
                last = Last::Value;
            }
            b'\'' => {
                i = s.quoted(i);
                last = Last::Value;
            }
            b'"' => {
                let three = s.0[i..].starts_with(b"\"\"");
                i = s.string(if three { i + 2 } else { i }, three, &mut open);
                last = in_text(&open, &s, i);
            }
            b'/' | b'$' => {
                if let Some(end) = slashy.end(&s, i - 1, last) {
                    (last, i) = (Last::Value, end);
                } else {
                    last = Last::Operator;
                }
            }
            b';' => {
                (last, starts, head) = (Last::Operator, true, false);
                continue;
            }
            b'.' => last = Last::Dot,
            b',' => last = Last::Item,
            // a function's own type, `def Map<String, List> f(`
            b'<' | b'>' if head => continue,
            b'+' | b'-' if s.at(i) == b && last != Last::Operator => {
                (last, i) = (Last::Value, i + 1);
            }
            b'-' if s.at(i) == b'>' => {
                (last, starts, head, i) = (Last::Operator, true, false, i + 1);
                continue;
            }
            _ => last = Last::Operator,
        }
        starts = false;
        head &= matches!(b, b'.' | b',' | b'[' | b']');
    }
    out
}

/// The last token at `i`, where a string in double quotes ends or its next `${` does.
fn in_text(open: &[Open], s: &Text, i: usize) -> Last<'static> {
    match open.last() {
        Some(Open::Text(_)) if s.at(i - 1) == b'{' => Last::Operator,
        _ => Last::Value,
    }
}

/// A file's bytes, with what can be read from a place in them. A place past the end is NUL.
struct Text<'a>(&'a [u8]);

impl Text<'_> {
    fn at(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }

    fn skip(&self, i: usize, f: impl Fn(u8) -> bool) -> usize {
        let rest = self.0.get(i..).unwrap_or_default();
        i + rest.iter().take_while(|b| f(**b)).count()
    }

    /// The name, keyword or number at `i`.
    fn word(&self, i: usize) -> &[u8] {
        let end = self.skip(i, |b| {
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || b >= 0x80
        });
        self.0.get(i..end).unwrap_or_default()
    }

    fn blanks(&self, i: usize) -> usize {
        self.skip(i, |b| matches!(b, b' ' | b'\t'))
    }

    /// The next token's place, after line ends and comments too.
    fn space(&self, mut i: usize) -> usize {
        loop {
            i = self.skip(i, |b| b.is_ascii_whitespace());
            if self.at(i) != b'/' || !matches!(self.at(i + 1), b'/' | b'*') {
                return i;
            }
            i = self.comment(i);
        }
    }

    /// The end of the comment that starts at `i`, before the line end of a `//`.
    fn comment(&self, i: usize) -> usize {
        if self.at(i + 1) == b'/' {
            return self.skip(i, |b| b != b'\n');
        }
        let body = &self.0[i + 2..];
        let end = body.windows(2).position(|w| w == b"*/");
        end.map_or(self.0.len(), |n| i + n + 4)
    }

    fn shebang(&self) -> usize {
        if self.0.starts_with(b"#!") {
            self.skip(0, |b| b != b'\n')
        } else {
            0
        }
    }

    /// Whether a statement whose last token ends before `i` ends there.
    fn line_ends(&self, i: usize) -> bool {
        matches!(self.at(i), b'\n' | b'\r' | b';' | b'}' | 0)
            || self.at(i) == b'/' && matches!(self.at(i + 1), b'/' | b'*')
    }

    /// The end of the type at `i`, and whether it is one in Groovy too, without type arguments
    /// and `?`. `several`: it can be more than one, `IOException | SQLException`.
    fn ty(&self, mut i: usize, several: bool) -> Option<(usize, bool)> {
        const PRIMITIVES: [&[u8]; 8] = [
            b"boolean", b"byte", b"char", b"double", b"float", b"int", b"long", b"short",
        ];
        let (mut depth, mut plain) = (0usize, true);
        loop {
            if depth > 0 && self.at(i) == b'?' {
                i += 1; // `Bag<?>`
            } else {
                let mut name = self.word(i);
                i += name.len();
                while self.at(i) == b'.' {
                    name = self.word(i + 1);
                    i += 1 + name.len();
                }
                let first = std::str::from_utf8(name).ok()?.chars().next()?;
                if !first.is_uppercase() && !PRIMITIVES.contains(&name) {
                    return None;
                }
                if self.at(i) == b'<' {
                    (depth, plain, i) = (depth + 1, false, self.blanks(i + 1));
                    continue;
                }
            }
            loop {
                if self.at(i) == b'?' {
                    (plain, i) = (false, i + 1);
                }
                let next = self.blanks(i);
                if depth > 0 && self.at(next) == b'>' {
                    (depth, i) = (depth - 1, next + 1);
                    continue;
                }
                if depth > 0 && self.at(next) == b',' || several && self.at(next) == b'|' {
                    i = self.blanks(next + 1);
                    break;
                }
                return (depth == 0).then_some((i, plain));
            }
        }
    }

    /// The types of a closure's parameters, `{ a: Path, b -> `, added to `out`, and where its
    /// statements start. None if it has no parameters, or none with a type.
    fn closure_parameters(&self, i: usize, out: &mut Vec<Type>) -> Option<usize> {
        let before = out.len();
        let mut at = self.space(i);
        let end = loop {
            let name = self.word(at);
            let mut end = at + name.len();
            let colon = self.blanks(end);
            if self.at(colon) == b':'
                && let Some((to, _)) = self.ty(self.blanks(colon + 1), false)
            {
                out.push(Type {
                    range: colon..to,
                    name: at,
                });
                end = to;
            }
            let next = self.space(end);
            match self.at(next) {
                _ if name.is_empty() => break None,
                b',' => at = self.space(next + 1),
                b'-' if self.at(next + 1) == b'>' => break Some(next + 2),
                _ => break None,
            }
        };
        let end = end.filter(|_| out.len() > before);
        if end.is_none() {
            out.truncate(before);
        }
        end
    }

    /// The end of the string in single quotes, one or three, whose first quote ends at `i`.
    fn quoted(&self, mut i: usize) -> usize {
        let three = self.0[i..].starts_with(b"''");
        i += if three { 2 } else { 0 };
        loop {
            match self.at(i) {
                b'\\' => i += 2,
                b'\'' if !three => return i + 1,
                b'\'' if self.0[i..].starts_with(b"'''") => return i + 3,
                b'\n' if !three => return i,
                _ if i >= self.0.len() => return self.0.len(),
                _ => i += 1,
            }
        }
    }

    /// The end of the string in double quotes whose text starts, or goes on, at `i`, or the end
    /// of the next `${` in it, which is put on `open`.
    fn string(&self, mut i: usize, three: bool, open: &mut Vec<Open>) -> usize {
        loop {
            match self.at(i) {
                b'\\' => i += 2,
                b'$' if self.at(i + 1) == b'{' => {
                    open.push(Open::Text(three));
                    return i + 2;
                }
                b'"' if !three => return i + 1,
                b'"' if self.0[i..].starts_with(b"\"\"\"") => return i + 3,
                b'\n' if !three => return i,
                _ if i >= self.0.len() => return self.0.len(),
                _ => i += 1,
            }
        }
    }
}

/// Finds the ends of `/../` and `$/../$`. A search that reached the end of the file isn't made
/// again.
#[derive(Default)]
struct Slashy {
    no_slash: bool,
    no_dollar: bool,
}

impl Slashy {
    /// The end of the string that the `/` or `$` at `i` starts, if it starts one.
    fn end(&mut self, s: &Text, i: usize, last: Last) -> Option<usize> {
        let value = match last {
            Last::Value | Last::Dot => true,
            // `x /re/` calls x, `x / y` divides
            Last::Word("return" | "in" | "assert" | "case" | "throw", ..) => false,
            Last::Word(..) => {
                let before = i.checked_sub(1).map_or(0, |i| s.at(i));
                !before.is_ascii_whitespace() || s.at(i + 1).is_ascii_whitespace()
            }
            Last::Item | Last::Operator => false,
        };
        if s.at(i) == b'$' {
            if self.no_dollar || s.at(i + 1) != b'/' {
                return None;
            }
            let end = s.0[i + 2..].windows(2).position(|w| w == b"/$");
            self.no_dollar = end.is_none();
            return end.map(|n| i + n + 4);
        }
        if value || self.no_slash {
            return None;
        }
        let called = matches!(last, Last::Word(..));
        let mut to = i + 1;
        loop {
            match s.at(to) {
                b'\\' => to += 2,
                b'/' => return Some(to + 1),
                b'\n' if called => return None,
                _ if to >= s.0.len() => {
                    self.no_slash = true;
                    return None;
                }
                _ => to += 1,
            }
        }
    }
}

#[cfg(test)]
mod tests;
