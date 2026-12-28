//! The patterns in rule options: CodeNarc's regular expressions, which are Java's, and its
//! wildcard names (`*Spec,*Test`).
//!
//! A config can come from an untrusted pull request, so matching must not backtrack: `regex-lite`
//! runs in time linear in the pattern times the text, whatever the pattern. Its `\w`, `\d`,
//! `\s` and `(?i)` are ASCII, as Java's are by default. `translate` writes the rest of what
//! Java reads differently the way `regex-lite` reads it, and refuses what can't be matched in
//! linear time or would mean something else.

use regex_lite::{Regex, RegexBuilder};
use std::cell::RefCell;

/// A regular expression from an option, as written and compiled.
#[derive(Clone, Debug)]
pub struct Pattern {
    text: String,
    /// Matches a whole name, as Groovy's `==~`.
    whole: Regex,
    /// Finds a match in a text, as Groovy's `=~`.
    part: Regex,
    /// The most work each character of a text can take to look for a match in: about the states
    /// of the compiled pattern, each of which can be alive at each character.
    work: usize,
    reach: Reach,
    longest: Option<Longest>,
}

/// How far on in a text a match can go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    /// No further than the line it starts in.
    Line,
    /// Past line breaks.
    Lines,
    /// Past line breaks, and whether it matches depends on where the text ends.
    End,
}

/// The reach of `java`, a Java regular expression, as far as its characters tell: one that
/// may match a line break is taken to.
fn reach(java: &str) -> Reach {
    let mut reach = Reach::Line;
    let mut multiline = false;
    let mut rest = java.chars();
    while let Some(c) = rest.next() {
        let after = rest.as_str();
        match c {
            '\\' => match rest.next() {
                Some('z' | 'Z') => return Reach::End,
                // a sign, or what is never a line break
                Some(e) if !e.is_alphanumeric() || "bBAdwSEhV".contains(e) => {}
                _ => reach = Reach::Lines,
            },
            '$' if !multiline => return Reach::End,
            '[' if after.starts_with('^') => reach = Reach::Lines,
            '(' if after.starts_with('?') => {
                let flags = after[1..].split([')', ':', '<']).next().unwrap_or("");
                if flags.contains('s') {
                    reach = Reach::Lines;
                }
                // for the whole pattern, which is mostly where it stands
                multiline |= after.len() + 1 == java.len()
                    && flags.contains('m')
                    && !flags.contains('-')
                    && after[1 + flags.len()..].starts_with(')');
            }
            c if c < ' ' => reach = Reach::Lines,
            _ => {}
        }
    }
    reach
}

/// The most work that all patterns and names of a config may take for one file, as `work`
/// counts it. The slowest take 3 to 6 ns for each, so about 3 seconds together, and a short
/// pattern can still read the largest file. Without a limit, a pattern that reads on to the end
/// for each match takes time quadratic in the file.
pub const MOST_WORK: usize = 600_000_000;

/// What is left of `MOST_WORK` for the file at hand, and the rules that asked for more.
struct Meter {
    left: usize,
    cut: Vec<&'static str>,
}

thread_local! {
    // a file is linted on one thread
    static METER: RefCell<Meter> = const {
        RefCell::new(Meter {
            left: MOST_WORK,
            cut: Vec::new(),
        })
    };
}

/// Starts on another file, with all of `MOST_WORK`.
pub fn start() {
    METER.with_borrow_mut(|m| {
        m.left = MOST_WORK;
        m.cut.clear();
    });
}

/// Asks to do `work`, before it is done. When that is more than is left, the answer is no.
pub fn spend(work: usize) -> bool {
    METER.with_borrow_mut(|m| match m.left.checked_sub(work) {
        Some(left) => {
            m.left = left;
            true
        }
        None => false,
    })
}

/// `spend` for an option of `rule`, which `cut` names when the answer was no.
pub fn spend_for(rule: &'static str, work: usize) -> bool {
    let may = spend(work);
    if !may {
        METER.with_borrow_mut(|m| {
            if !m.cut.contains(&rule) {
                m.cut.push(rule);
            }
        });
    }
    may
}

/// The rules for which `spend_for` said no.
pub fn cut() -> Vec<&'static str> {
    METER.with_borrow_mut(|m| std::mem::take(&mut m.cut))
}

/// The pattern of an option of `rule`, which counts what it reads (`spend_for`). Where that is
/// too much, everything matches, and the rule says so.
#[derive(Clone, Copy)]
pub struct Counted<'o> {
    pub pattern: &'o Pattern,
    pub rule: &'static str,
}

impl Counted<'_> {
    pub fn text(&self) -> &str {
        &self.pattern.text
    }

    /// `Pattern::matches`.
    pub fn matches(&self, s: &str) -> bool {
        !spend_for(self.rule, self.pattern.work(s.len())) || self.pattern.matches(s)
    }

    /// `Pattern::finds`.
    pub fn finds(&self, s: &str) -> bool {
        !spend_for(self.rule, self.pattern.work(s.len())) || self.pattern.finds(s)
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Pattern) -> bool {
        self.text == other.text
    }
}

/// The most memory a compiled pattern may take, in bytes, which bounds the work for each
/// character of the text: `(a{900}){900}` is refused. Real ones take less than a tenth of this.
const MAX_SIZE: usize = 1 << 18;
/// The memory of one state of a compiled pattern. One with many targets or ranges, which take
/// time as well, has more.
const STATE: usize = 32;

/// The longest pattern taken: real ones have at most a few hundred bytes.
const MAX_PATTERN: usize = 10_000;

impl Pattern {
    pub fn new(java: &str) -> Result<Pattern, String> {
        if java.len() > MAX_PATTERN {
            return Err(format!("longer than {MAX_PATTERN} bytes"));
        }
        let re = translate(java)?;
        // in both, `.` leaves out `\r` too, and `(?m)$` matches before `\r\n`
        let within = |re: &str, size| RegexBuilder::new(re).crlf(true).size_limit(size).build();
        let build = |re: &str| within(re, MAX_SIZE);
        // its memory, to an eighth: the smallest limit that it builds within
        let mut limit = 8 * STATE;
        let mut part = loop {
            match within(&re, limit) {
                Err(e) if limit == MAX_SIZE => return Err(e.to_string()),
                Err(_) => limit *= 2,
                Ok(part) => break part,
            }
        };
        let mut step = limit / 4;
        while step >= limit / 16 && step >= STATE {
            if let Ok(re) = within(&re, limit - step) {
                (part, limit) = (re, limit - step);
            }
            step /= 2;
        }
        // and the few states around it in `whole`
        let work = limit / STATE + 4;
        // with `(?x)`, the last line can be a comment, which the `)` must not be in
        let whole = build(&format!(r"\A(?:{re})\z"))
            .or_else(|_| build(&format!("\\A(?:{re}\n)\\z")))
            .map_err(|e| e.to_string())?;
        let reach = reach(java);
        Ok(Pattern {
            text: java.to_string(),
            whole,
            part,
            work,
            reach,
            longest: (reach != Reach::Line).then(|| Longest::new(&re)).flatten(),
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the whole of `s` matches: Groovy's `s ==~ pattern`.
    pub fn matches(&self, s: &str) -> bool {
        self.whole.is_match(s)
    }

    /// Whether some part of `s` matches: Groovy's `s =~ pattern`.
    pub fn finds(&self, s: &str) -> bool {
        self.part.is_match(s)
    }

    /// The first part of `s` from byte `from` on that matches. Finding it can take reading all
    /// of the rest of `s`.
    pub fn find_at(&self, s: &str, from: usize) -> Option<std::ops::Range<usize>> {
        self.part.find_at(s, from).map(|m| m.range())
    }

    /// The most work a search of `chars` characters can take (`spend`).
    pub fn work(&self, chars: usize) -> usize {
        self.work.saturating_mul(chars.saturating_add(1))
    }

    pub fn reach(&self) -> Reach {
        self.reach
    }

    /// How long a match in `src` can be at most, as far as this can tell without looking for
    /// one, and as far as `spend` allows.
    pub fn longest(&self, src: &str) -> usize {
        self.longest
            .as_ref()
            .and_then(|l| {
                let work = l.work.saturating_mul(src.len() + 1);
                (l.runs.is_empty() || spend(work)).then(|| l.of(src))
            })
            .unwrap_or(src.len())
    }
}

/// What the length of a pattern's matches depends on. In `instanceof\s+(A|B)`, all but the
/// `\s+` takes at most 12 characters, and that no more than the longest run of white space.
#[derive(Clone, Debug)]
struct Longest {
    /// The most characters outside of what repeats without an end.
    fixed: usize,
    /// For each part that repeats without an end, what finds a run of characters that can be in
    /// it, and how many times the part can come.
    runs: Vec<(Regex, usize)>,
    /// The work for each character to find them.
    work: usize,
}

/// A group in a pattern while it is read, or all of it.
#[derive(Default)]
struct Group {
    fixed: usize,
    /// As in `Longest`, with the characters as a pattern.
    runs: Vec<(String, usize)>,
    /// Every character it can match, each as a pattern.
    chars: Vec<String>,
}

/// The most parts that repeat without an end; with more, `Longest` isn't worth its time.
const MOST_RUNS: usize = 4;

impl Longest {
    /// For `re`, which regex-lite reads. `None` for one with something rare in it.
    fn new(re: &str) -> Option<Longest> {
        let mut rest = re;
        // flags for all of it
        let mut flags = "";
        if let Some(i) = re.strip_prefix("(?").and_then(|r| r.find([')', ':']))
            && re[2 + i..].starts_with(')')
            && re[2..2 + i].chars().all(|c| "ims".contains(c))
        {
            (flags, rest) = re.split_at(i + 3);
        }
        let mut groups = vec![Group::default()];
        while let Some(c) = rest.chars().next() {
            let mut used = c.len_utf8();
            let mut last = Group::default();
            match c {
                '|' | '^' | '$' => {
                    rest = &rest[used..];
                    continue;
                }
                '(' => {
                    if rest.starts_with("(?:") {
                        used = 3;
                    } else if rest.starts_with("(?") {
                        return None;
                    }
                    groups.push(Group::default());
                    rest = &rest[used..];
                    continue;
                }
                ')' => last = groups.pop()?,
                '[' => {
                    let mut escaped = false;
                    used =
                        1 + rest[1..].find(|c| {
                            let end = c == ']' && !escaped;
                            escaped = c == '\\' && !escaped;
                            end
                        })? + 1;
                    if matches!(&rest[..used], "[]" | "[^]") {
                        return None;
                    }
                }
                '\\' => {
                    let e = rest[1..].chars().next()?;
                    used += e.len_utf8();
                    if "bBAz".contains(e) {
                        rest = &rest[used..];
                        continue;
                    }
                    used += match e {
                        'x' | 'u' if rest[used..].starts_with('{') => rest[used..].find('}')? + 1,
                        'x' => 2,
                        'u' => 4,
                        _ => 0,
                    };
                }
                _ => {}
            }
            if c != ')' {
                last.fixed = 1;
                last.chars.push(rest.get(..used)?.to_string());
            }
            rest = &rest[used..];
            // how many times it can come, `None` without an end
            let (used, times) = match rest.chars().next() {
                Some('*' | '+') => (1, None),
                Some('?') => (1, Some(1)),
                Some('{') => {
                    let end = rest.find('}')?;
                    let most = rest[1..end].rsplit(',').next()?.trim();
                    (end + 1, most.parse().ok())
                }
                _ => (0, Some(1)),
            };
            rest = &rest[used..];
            if used > 0 {
                rest = rest.strip_prefix('?').unwrap_or(rest);
            }
            let to = groups.last_mut()?;
            if let Some(n) = times {
                to.fixed = to.fixed.checked_add(last.fixed.checked_mul(n)?)?;
                for (run, most) in last.runs {
                    to.runs.push((run, most.checked_mul(n)?));
                }
            } else if !last.chars.is_empty() {
                to.runs.push((last.chars.join("|"), 1));
            }
            to.chars.append(&mut last.chars);
            if to.runs.len() > MOST_RUNS {
                return None;
            }
        }
        let [all] = &groups[..] else { return None };
        let mut work = 0;
        let mut runs = Vec::new();
        for (run, times) in &all.runs {
            let size = 1 << 12;
            let re = RegexBuilder::new(&format!("{flags}(?:{run})+"))
                .crlf(true)
                .size_limit(size)
                .build();
            runs.push((re.ok()?, *times));
            work += size / STATE;
        }
        Some(Longest {
            fixed: all.fixed,
            runs,
            work,
        })
    }

    fn of(&self, src: &str) -> usize {
        let run = |re: &Regex| re.find_iter(src).map(|m| m.len()).max().unwrap_or(0);
        self.runs.iter().fold(self.fixed, |n, (re, times)| {
            n.saturating_add(run(re).saturating_mul(*times))
        })
    }
}

/// Java's `\h` and `\v`, as the inside of a character class.
const HORIZONTAL: &str = r"\t\x20\x{a0}\x{1680}\x{180e}\x{2000}-\x{200a}\x{202f}\x{205f}\x{3000}";
const VERTICAL: &str = r"\n\x0b\f\r\x{85}\x{2028}\x{2029}";

/// `java`, a Java regular expression, as one `regex-lite` reads the same way; an error says
/// what in it isn't supported.
fn translate(java: &str) -> Result<String, String> {
    let mut out = String::with_capacity(java.len());
    let mut rest = java;
    // in a character class: whether an item such as `\w` came last, after which Java takes
    // a `-` as it stands
    let mut class: Option<bool> = None;
    // a quantifier came last, which `+` would make possessive
    let mut quantified = false;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        let was_quantified = std::mem::take(&mut quantified);
        let mut used = c.len_utf8();
        match (c, class) {
            ('\\', _) => {
                let Some(e) = after.chars().next() else {
                    return Err("it ends in a `\\` that escapes nothing".into());
                };
                used += e.len_utf8();
                let set = |inside: &str| match class {
                    Some(_) => inside.to_string(),
                    None => format!("[{inside}]"),
                };
                match e {
                    'h' => out += &set(HORIZONTAL),
                    'v' => out += &set(VERTICAL),
                    'e' => out += r"\x1b",
                    'H' if class.is_none() => out += &format!("[^{HORIZONTAL}]"),
                    'V' if class.is_none() => out += &format!("[^{VERTICAL}]"),
                    'R' if class.is_none() => out += &format!(r"(?:\r\n|[{VERTICAL}])"),
                    'Q' if class.is_none() => {
                        let quoted = &after[1..];
                        let end = quoted.find(r"\E").unwrap_or(quoted.len());
                        out += &regex_lite::escape(&quoted[..end]);
                        used += (end + 2).min(quoted.len());
                    }
                    '1'..='9' | 'k' => {
                        return Err(format!("a backreference (`\\{e}`) is not supported"));
                    }
                    'p' | 'P' => {
                        return Err(format!(
                            "`\\{e}` classes are not supported; write the characters, as in `[A-Za-z]`"
                        ));
                    }
                    'x' | 'u' if after[1..].starts_with('{') => {
                        let end = after.find('}').ok_or("a `{` without its `}`")?;
                        out.push('\\');
                        out += &after[..=end];
                        used = 2 + end;
                    }
                    'a' | 'd' | 'D' | 'f' | 'n' | 'r' | 's' | 'S' | 't' | 'u' | 'w' | 'W' | 'x' => {
                        out.push('\\');
                        out.push(e);
                    }
                    'A' | 'b' | 'B' | 'z' if class.is_none() => {
                        out.push('\\');
                        out.push(e);
                    }
                    e if e.is_ascii_alphanumeric() => {
                        return Err(format!("`\\{e}` is not supported"));
                    }
                    // `\<` is a word boundary to regex-lite
                    e if !e.is_ascii() || matches!(e, '<' | '>') => out.push(e),
                    e => {
                        out.push('\\');
                        out.push(e);
                    }
                }
                if class.is_some() {
                    class = Some(matches!(e, 'd' | 'D' | 's' | 'S' | 'w' | 'W' | 'h' | 'v'));
                }
            }
            ('[', None) => {
                class = Some(false);
                out.push('[');
                if after.starts_with('^') {
                    out.push('^');
                    used += 1;
                }
            }
            ('[', Some(_)) => {
                return Err(
                    "a `[` inside a character class is not supported; write `\\[` for the character"
                        .into(),
                );
            }
            ('&', Some(_)) if after.starts_with('&') => {
                return Err("`&&` in a character class is not supported".into());
            }
            (']', Some(_)) => {
                class = None;
                out.push(']');
            }
            ('-', Some(true)) => {
                out += r"\-";
                class = Some(false);
            }
            // regex-lite reads `~~` as an operator
            ('~', Some(_)) => {
                out += r"\~";
                class = Some(false);
            }
            (c, Some(_)) => {
                out.push(c);
                class = Some(false);
            }
            ('(', None) if after.starts_with('?') => {
                let flags = &after[1..];
                if let Some(look) = ["=", "!", "<=", "<!"]
                    .iter()
                    .find(|l| flags.starts_with(**l))
                {
                    return Err(format!(
                        "lookahead and lookbehind (`(?{look}`) are not supported"
                    ));
                }
                if flags.starts_with('>') {
                    return Err("an atomic group (`(?>`) is not supported".into());
                }
                if !flags.starts_with('<') {
                    let end = flags.find([')', ':']).unwrap_or(flags.len());
                    if let Some(f) = flags[..end].chars().find(|f| !"imsx-".contains(*f)) {
                        return Err(format!("the flag `{f}` is not supported"));
                    }
                }
                out += "(?";
                used += 1;
            }
            ('*' | '+' | '?', None) => {
                if was_quantified && c == '+' {
                    return Err(
                        "a possessive quantifier (`*+`, `++`, `?+`) is not supported".into(),
                    );
                }
                if was_quantified && c == '*' {
                    return Err("a `*` has nothing to repeat".into());
                }
                out.push(c);
                // the `?` of `*?` ends the quantifier
                quantified = !(was_quantified && c == '?');
            }
            ('{', None) => {
                let end = after.find('}').ok_or("a `{` without its `}`")?;
                out.push('{');
                out += &after[..=end];
                used += end + 1;
                quantified = true;
            }
            (c, None) => out.push(c),
        }
        rest = &rest[used..];
    }
    Ok(out)
}

/// CodeNarc's comma-separated names, in which `*` matches any run of characters, `?` any
/// one, and neither a `/`; `**` matches that too.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Names {
    text: String,
    names: Vec<Vec<Part>>,
    /// How many parts the names have together, and one for each name.
    length: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Char(char),
    One,
    Run,
    Deep,
}

impl Names {
    pub fn new(text: &str) -> Names {
        let name = |s: &str| {
            let mut parts = Vec::new();
            for c in s.chars() {
                match (c, parts.last()) {
                    ('*', Some(Part::Run)) => {
                        parts.pop();
                        parts.push(Part::Deep);
                    }
                    ('*', Some(Part::Deep)) => {}
                    ('*', _) => parts.push(Part::Run),
                    ('?', _) => parts.push(Part::One),
                    (c, _) => parts.push(Part::Char(c)),
                }
            }
            parts
        };
        let names = text.split(',').map(str::trim).filter(|s| !s.is_empty());
        let names: Vec<_> = names.map(name).collect();
        Names {
            text: text.to_string(),
            length: names.iter().map(|n| n.len() + 1).sum(),
            names,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The most work that comparing a text of `chars` characters can take (`spend`).
    pub fn work(&self, chars: usize) -> usize {
        self.length.saturating_mul(chars.saturating_add(1)) / 2 + 1
    }

    /// Whether `s` is one of the names. Takes at most the names' length times that of `s`.
    pub fn matches(&self, s: &str) -> bool {
        self.names.iter().any(|name| {
            // which beginnings of the name match what was read so far
            let mut at = vec![false; name.len() + 1];
            at[0] = true;
            // a run can be empty
            let skip = |at: &mut [bool]| {
                for (i, p) in name.iter().enumerate() {
                    at[i + 1] |= at[i] && matches!(p, Part::Run | Part::Deep);
                }
            };
            skip(&mut at);
            for c in s.chars() {
                for (i, p) in name.iter().enumerate().rev() {
                    at[i + 1] = match p {
                        Part::Char(x) => at[i] && *x == c,
                        Part::One => at[i] && c != '/',
                        Part::Run => at[i + 1] && c != '/',
                        Part::Deep => at[i + 1],
                    };
                }
                at[0] = false;
                skip(&mut at);
            }
            at[name.len()]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_long_a_match_can_be() {
        let src = "x   y = \"abc\"\r\n\n\n// a longer line than the others \u{e9}\nz".to_string();
        let all = src.len();
        for (re, want) in [
            ("ab|c", 3),
            (r"(?i)\bAB{2,3}\x41\x{42}\u0043\n$", 8),
            (r"a\s+(b|cd)", 1 + 4 + 3),
            (r"(?:a\s*b){3}", 3 * (2 + 4)),
            (r"(\n)+c", 3 + 1),
            (r"(?:x\s|[ y])*", 6),
            (r"[^\]\n]*?c", 36),
            ("(?s)a.*", all + 1),
            // too much to tell
            (r"(?:a(?s:.)b)", all),
            ("a*b*c*d*e*", all),
        ] {
            let is = Longest::new(&translate(re).unwrap()).map_or(all, |l| l.of(&src));
            assert_eq!(is, want, "{re}");
        }
    }

    #[test]
    fn a_short_pattern_can_read_the_largest_file() {
        for re in [
            "TODO",
            r"\s*//\s*TODO",
            r"(?i)\bpassword\s*=",
            r"System\.out\.print",
        ] {
            let work = Pattern::new(re).unwrap().work(10 << 20);
            assert!(work < MOST_WORK, "{re}: {work}");
        }
    }

    #[test]
    fn how_far_a_match_can_go() {
        for (re, want) in [
            (r"a.*b|\bc\d+\S", Reach::Line),
            ("(?m)^a$", Reach::Line),
            ("(?im)^a$", Reach::Line),
            (r"\$a[$x]?".trim_end_matches("[$x]?"), Reach::Line),
            (r"a\s+b", Reach::Lines),
            ("[^a]", Reach::Lines),
            ("(?s)a.b", Reach::Lines),
            ("a\nb", Reach::Lines),
            (r"\W", Reach::Lines),
            (r"(?m)a\s$", Reach::Lines),
            ("a$", Reach::End),
            ("(?:(?m)a)$", Reach::End),
            (r"a\z", Reach::End),
        ] {
            assert_eq!(Pattern::new(re).unwrap().reach(), want, "{re}");
        }
        // about its states, and more for one with many to go to
        let work = |re: &str| Pattern::new(re).unwrap().work(0);
        assert!((7..=12).contains(&work("TODO")));
        assert!((900..1_100).contains(&work("(?:a{90}){10}")));
        assert!(work("(?:ab|cd|ef)*") > work("abcdef"));
        assert!(work("[acegikmoqsuwy]") > work("[a-z]") + 2);
    }

    #[test]
    fn java_patterns_match_what_java_matches() {
        // the kinds of pattern public CodeNarc configurations use
        let cases: &[(&str, &[&str], &[&str])] = &[
            (r"^[A-Z][\$a-zA-Z0-9]*$", &["A", "Ab$1"], &["a", "A_b"]),
            (r"([A-Z]\w*\$?)*", &["", "A", "Foo$Bar"], &["foo", "A-B"]),
            (
                r"^[a-z][\$_a-zA-Z0-9]*$|^.*\s.*$",
                &["foo_1", "a feature"],
                &["Foo", "a-b"],
            ),
            (r"^[A-Z]([a-zA-Z0-9$_])*\b", &["Ab_"], &["a"]),
            (r"[a-z][\w\s'\(\)]*", &["it's (a) test"], &["It"]),
            (r"/^[a-z]/", &[], &["a"]),
            (
                r"[a-z](?:[a-zA-Z]|[0-9]+(?:_[0-9]+)*)*",
                &["a1_2b"],
                &["a_b"],
            ),
            (
                r"(make|create|build)([A-Z0-9]{1})(.*)",
                &["makeIt"],
                &["maker"],
            ),
            // `-` after `\s` is itself
            (r"[^\s-\(]\{", &["a{"], &["-{", "({", " {"]),
            (r"[\w\-<>\[\], ?]+", &["Map<A, B>[]"], &["a.b"]),
            (r"\<a\>", &["<a>"], &["a"]),
            (r"\h", &[" ", "\t", "\u{a0}"], &["\n", "a"]),
            (r"[\h]\H\v", &[" a\n"], &["a \n"]),
            (r"\Qa.b\E+", &["a.b", "a.bb"], &["axb"]),
            (r"\u6d4b\x41\x{42}", &["测AB"], &["AB"]),
            (
                "(?x)\n  [A-Z]  # one capital\n  \\w*  # the rest",
                &["Ab"],
                &["ab"],
            ),
            (r"(?i)todo", &["TODO", "ToDo"], &["to do"]),
            ("a*?b", &["aab"], &["aa"]),
            ("a{2,3}", &["aa", "aaa"], &["a", "aaaa"]),
            (r"[~~\&-]", &["~", "&", "-"], &["a"]),
            // ASCII only, as Java's
            (r"\w+", &["ab"], &["é"]),
            (".", &["é", "测"], &["\n", "\r"]),
        ];
        for (re, yes, no) in cases {
            let p = Pattern::new(re).unwrap_or_else(|e| panic!("{re}: {e}"));
            for s in *yes {
                assert!(p.matches(s), "{re} should match {s}");
            }
            for s in *no {
                assert!(!p.matches(s), "{re} should not match {s}");
            }
        }
        // a part of a text
        let p = Pattern::new(r"(?m)^\s*static\s+\w+$").unwrap();
        assert!(p.finds("class A {\r\n  static foo\r\n}\r\n") && !p.matches("x static foo"));
        assert!(!p.finds("// static foo\n"));
        assert!(Pattern::new("ignore|ignored").unwrap().finds("toignore"));
    }

    #[test]
    fn what_is_not_supported_is_an_error_that_says_so() {
        for (re, why) in [
            (
                r"static\s+(?!final\b)\w+",
                "lookahead and lookbehind (`(?!`)",
            ),
            ("(?<=a)b", "lookahead and lookbehind (`(?<=`)"),
            (r"(a)\1", r"a backreference (`\1`)"),
            (r"(?<n>a)\k<n>", r"a backreference (`\k`)"),
            ("a*+b", "a possessive quantifier"),
            ("a{2}+b", "a possessive quantifier"),
            ("(?>a)b", "an atomic group"),
            (r"\p{Upper}\w*", r"`\p` classes"),
            ("[a-z&&b]", "`&&` in a character class"),
            ("[a[bc]]", "a `[` inside a character class"),
            (r"\Gab", r"`\G` is not supported"),
            ("(?u)a", "the flag `u`"),
            ("a**", "nothing to repeat"),
            ("*a", "repetition operator must be applied"),
            ("(a", "open group"),
            ("[a", "class"),
            ("a\\", "escapes nothing"),
            ("a{2", "a `{` without its `}`"),
        ] {
            let e = Pattern::new(re).expect_err(re);
            assert!(e.contains(why), "{re}: {e}");
        }
        assert!(Pattern::new(&"a".repeat(MAX_PATTERN + 1)).is_err());
        // a pattern that would need gigabytes is refused, not built
        assert!(Pattern::new("((a{1000}){1000}){1000}").is_err());
    }

    #[test]
    fn matching_does_not_backtrack() {
        // CodeNarc's default for ClassName, which takes Java exponential time on this name
        let p = Pattern::new(r"([A-Z]\w*\$?)*").unwrap();
        let run = |n: usize| assert!(!p.matches(&("A".repeat(n) + "-")));
        crate::scaling::assert_scales_up_to("a long name", run, 250, 16_000, 4, 8);
        let names = Names::new("*a*a*a*a*a*a*b");
        let run = |n: usize| assert!(!names.matches(&"a".repeat(n)));
        crate::scaling::assert_scales_up_to("wildcards", run, 250, 16_000, 4, 8);
    }

    #[test]
    fn wildcard_names() {
        let m = |names: &str, s: &str| Names::new(names).matches(s);
        assert!(m("*Spec,*Test", "FooTest") && m("*Spec, *Test", "FooTest"));
        assert!(!m("*Spec,*Test", "Testing") && !m("", "a") && !m(",", ""));
        assert!(m("a?c", "abc") && !m("a?c", "ac") && !m("a?c", "a/c"));
        assert!(!m("a*b", "a/b") && m("a**b", "a/x/b") && m("a**b", "ab"));
        assert!(m("**/x*.groovy", "a/b/xy.groovy"));
        assert!(!m("**/x*.groovy", "a/b/xy/z.groovy"));
        assert!(m("a.b", "a.b") && !m("a.b", "axb"), "a dot is a dot");
        assert!(m("*Spec$*", "FooSpec$Inner"));
    }
}
