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
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};

/// A regular expression from an option. All with the same text are one, which is compiled once.
#[derive(Clone, Debug)]
pub struct Pattern(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    text: String,
    /// What `text` says, or each part of it where it is a list (`Pattern::any`).
    parts: Vec<Translated>,
    list: bool,
    number: usize,
    /// Made when it is first needed, or by `Pattern::check`.
    made: OnceLock<Made>,
}

#[derive(Debug)]
struct Compiled {
    /// Matches a whole name, as Groovy's `==~`.
    whole: Regex,
    /// Finds a match in a text, as Groovy's `=~`.
    part: Regex,
    /// The most work each character of a text can take to look for a match in: about the states
    /// of the compiled pattern, each of which can be alive at each character.
    work: usize,
    longest: Option<Longest>,
    /// For a pattern with a `^` for each line, `whole` and `part` where that doesn't match: in
    /// Java it doesn't at the end of a text, not even after a line break.
    at_end: Option<(Regex, Regex)>,
}

/// A pattern that was compiled, or why it can't be.
#[derive(Debug)]
struct Made {
    compiled: Result<Compiled, String>,
    /// The memory it takes, and where that is counted. One that can't be compiled counts as
    /// the largest that can, for the time it took to find out.
    size: usize,
    counted: Arc<AtomicUsize>,
}

impl Drop for Made {
    fn drop(&mut self) {
        self.counted.fetch_sub(self.size, Ordering::Relaxed);
    }
}

/// Set by a run that doesn't lint, which needs no pattern: `Pattern::check` then does nothing.
pub static UNUSED: AtomicBool = AtomicBool::new(false);

/// The most memory all compiled patterns may take together, in bytes. That is room for 300 of
/// the largest in public configurations, and bounds the time it takes to compile them too.
/// This counts them as compiled. Each thread that matches with them takes up to four times
/// that as well, which regex-lite keeps for the next match.
pub const MOST_MEMORY: usize = 8 << 20;

/// The patterns in use on this thread, which loads all configs of a run.
#[derive(Default)]
struct Pool {
    /// By whether it is a list, and the text.
    known: HashMap<(bool, String), Weak<Shared>>,
    size: Arc<AtomicUsize>,
    /// While a `Hold` lives, all that were asked for.
    held: Option<Vec<Pattern>>,
}

thread_local! {
    static POOL: RefCell<Pool> = RefCell::default();
}

/// Whether the patterns in use take more than `MOST_MEMORY`.
pub fn over() -> bool {
    POOL.with_borrow(|p| p.size.load(Ordering::Relaxed) > MOST_MEMORY)
}

/// The error for a config where `over` is true.
pub fn too_much() -> String {
    format!(
        "with its regular expressions, those of the configurations in use take more than {} MB of memory, the most allowed",
        MOST_MEMORY >> 20
    )
}

/// While it lives, patterns stay compiled that nothing else uses: a configuration that is
/// converted has each one read twice.
pub struct Hold(Option<Vec<Pattern>>);

pub fn hold() -> Hold {
    Hold(POOL.with_borrow_mut(|p| p.held.replace(Vec::new())))
}

impl Drop for Hold {
    fn drop(&mut self) {
        let before = self.0.take();
        // dropped after the borrow ends
        let _held = POOL.with_borrow_mut(|p| std::mem::replace(&mut p.held, before));
    }
}

/// How far on in a text a match can go.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Reach {
    /// No further than the line it starts in.
    Line,
    /// Past line breaks.
    Lines,
    /// Past line breaks, and whether it matches depends on where the text ends.
    End,
}

/// The most work that all patterns and names of a config may take for one file, as `work`
/// counts it. That is several seconds for the slowest patterns: 3 s measured on an idle build
/// machine, 6 s on a busy server. A short pattern can still read the largest file. Without a
/// limit, a pattern that reads on to the end for each match takes time quadratic in the file.
pub const MOST_WORK: usize = 600_000_000;

/// What is left of `MOST_WORK` for the file at hand, and the rules that asked for more.
struct Meter {
    left: usize,
    cut: Vec<&'static str>,
    /// Whether anything was refused, for whichever rule.
    refused: bool,
    /// While a file is fixed, what `ask` answered, by a hash of what was asked.
    known: Option<HashMap<u64, Option<bool>, RandomState>>,
    /// All work done on this thread, for tests.
    #[cfg(test)]
    done: usize,
}

thread_local! {
    // a file is linted on one thread
    static METER: RefCell<Meter> = const {
        RefCell::new(Meter {
            left: MOST_WORK,
            cut: Vec::new(),
            refused: false,
            known: None,
            #[cfg(test)]
            done: 0,
        })
    };
}

/// Starts on another file, with all of `MOST_WORK`, or on the next text of one that is being
/// fixed, with what is left.
pub fn start() {
    if !is_fixing() {
        start_with(MOST_WORK);
    }
}

pub fn start_with(left: usize) {
    METER.with_borrow_mut(|m| {
        m.left = left;
        m.cut.clear();
        m.refused = false;
    });
}

/// While it lives, one file is fixed: all lints of its texts have one `MOST_WORK` together,
/// and what one of them asked is not asked again. So a lint after an edit gets the answers
/// that the one before got, even where those were refusals, and pays only for new names.
/// Within another one, this does nothing.
pub struct Fixing {
    outermost: bool,
}

pub fn fixing() -> Fixing {
    let outermost = !is_fixing();
    if outermost {
        start();
        METER.with_borrow_mut(|m| m.known = Some(HashMap::default()));
    }
    Fixing { outermost }
}

impl Drop for Fixing {
    fn drop(&mut self) {
        if self.outermost {
            METER.with_borrow_mut(|m| m.known = None);
        }
    }
}

pub fn is_fixing() -> bool {
    METER.with_borrow(|m| m.known.is_some())
}

/// A number of its own for a pattern or a list of names, which its copies have too.
fn number() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What `of` says, the `number` of the pattern or the names in an option of `rule`, of `s`,
/// which takes `work`; `None` when that is too much.
fn ask(
    rule: &'static str,
    of: usize,
    whole: bool,
    s: &str,
    work: usize,
    answer: impl FnOnce() -> bool,
) -> Option<bool> {
    let key = METER.with_borrow(|m| {
        m.known
            .as_ref()
            .map(|k| k.hasher().hash_one((of, whole, s)))
    });
    let known = |m: &mut Meter| m.known.as_ref()?.get(&key?).copied();
    if let Some(known) = METER.with_borrow_mut(known) {
        return known;
    }
    let answer = spend_for(rule, work).then(answer);
    METER.with_borrow_mut(|m| {
        if let (Some(all), Some(key)) = (&mut m.known, key) {
            all.insert(key, answer);
        }
    });
    answer
}

/// Asks to do `work`, before it is done. When that is more than is left, the answer is no.
pub fn spend(work: usize) -> bool {
    METER.with_borrow_mut(|m| match m.left.checked_sub(work) {
        Some(left) => {
            m.left = left;
            #[cfg(test)]
            {
                m.done += work;
            }
            true
        }
        None => {
            m.refused = true;
            false
        }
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

/// The rules for which `spend_for` said no. None while a file is fixed: that is for the lint
/// of the result to say.
pub fn cut() -> Vec<&'static str> {
    let cut = METER.with_borrow_mut(|m| std::mem::take(&mut m.cut));
    if is_fixing() { Vec::new() } else { cut }
}

/// Whether the last lint on this thread left something out because it took too much work.
pub fn refused() -> bool {
    METER.with_borrow(|m| m.refused)
}

#[cfg(test)]
pub fn done() -> usize {
    METER.with_borrow(|m| m.done)
}

/// The pattern of an option of `rule`, which counts what it reads (`spend_for`). Where that is
/// too much, everything matches, and the rule says so.
#[derive(Clone, Copy)]
pub struct Counted<'o> {
    pub pattern: &'o Pattern,
    pub rule: &'static str,
}

impl Counted<'_> {
    fn ask(&self, s: &str, whole: bool) -> bool {
        let p = self.pattern;
        let number = p.0.number;
        let answer = || if whole { p.matches(s) } else { p.finds(s) };
        ask(self.rule, number, whole, s, p.work(s.len()), answer).unwrap_or(true)
    }

    pub fn text(&self) -> &str {
        self.pattern.text()
    }

    /// `Pattern::matches`.
    pub fn matches(&self, s: &str) -> bool {
        self.ask(s, true)
    }

    /// `Pattern::finds`.
    pub fn finds(&self, s: &str) -> bool {
        self.ask(s, false)
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Pattern) -> bool {
        self.text() == other.text()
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

/// The patterns in a list of them.
fn items(list: &str) -> Vec<&str> {
    let (mut all, mut start, mut depth) = (Vec::new(), 0, 0usize);
    let mut escaped = false;
    for (i, c) in list.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match c {
            '\\' => escaped = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                all.push(list[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    all.push(list[start..].trim());
    all.retain(|p| !p.is_empty());
    all
}

impl Compiled {
    /// The pattern `re`, and the memory it takes.
    fn new(re: &str, reach: Reach, at_end: Option<&str>) -> Result<(Compiled, usize), String> {
        // in both, `(?m)$` matches before `\r\n`
        let within = |re: &str, size| RegexBuilder::new(re).crlf(true).size_limit(size).build();
        let build = |re: &str| within(re, MAX_SIZE);
        // its memory, to an eighth: the smallest limit that it builds within
        let mut limit = 8 * STATE;
        let mut part = loop {
            match within(re, limit) {
                Err(e) if limit == MAX_SIZE => return Err(e.to_string()),
                Err(_) => limit *= 2,
                Ok(part) => break part,
            }
        };
        let mut step = limit / 4;
        while step >= limit / 16 && step >= STATE {
            if let Ok(re) = within(re, limit - step) {
                (part, limit) = (re, limit - step);
            }
            step /= 2;
        }
        // and the few states around it in `whole`
        let work = limit / STATE + 4;
        let all = |re: &str| build(&format!(r"\A(?:{re})\z")).map_err(|e| e.to_string());
        let whole = all(re)?;
        let at_end = match at_end {
            Some(re) => Some((all(re)?, build(re).map_err(|e| e.to_string())?)),
            None => None,
        };
        let longest = (reach != Reach::Line).then(|| Longest::new(re)).flatten();
        let runs = longest.as_ref().map_or(0, |l| l.work * STATE);
        let compiled = Compiled {
            whole,
            part,
            work,
            longest,
            at_end,
        };
        let both = if compiled.at_end.is_some() { 4 } else { 2 };
        Ok((compiled, both * limit + runs))
    }
}

impl Pattern {
    /// The pattern `java`. What can be wrong with it is an error here or in `check`.
    pub fn new(java: &str) -> Result<Pattern, String> {
        Pattern::shared(java, false, || Ok(vec![translate(java)?]))
    }

    /// The one with this `text` that is in use, or a new one of what `read` makes of it.
    fn shared(
        text: &str,
        list: bool,
        read: impl FnOnce() -> Result<Vec<Translated>, String>,
    ) -> Result<Pattern, String> {
        if text.len() > MAX_PATTERN {
            return Err(format!("longer than {MAX_PATTERN} bytes"));
        }
        let key = (list, text.to_string());
        let known = POOL.with_borrow(|p| p.known.get(&key).and_then(Weak::upgrade));
        let pattern = match known {
            Some(p) => Pattern(p),
            None => {
                let parts = read()?;
                let p = Arc::new(Shared {
                    text: text.to_string(),
                    number: number(),
                    parts,
                    list,
                    made: OnceLock::new(),
                });
                POOL.with_borrow_mut(|pool| {
                    if pool.known.len() >= 64 && pool.known.len().is_power_of_two() {
                        pool.known.retain(|_, p| p.strong_count() > 0);
                    }
                    pool.known.insert(key, Arc::downgrade(&p));
                });
                Pattern(p)
            }
        };
        POOL.with_borrow_mut(|p| p.held.iter_mut().for_each(|h| h.push(pattern.clone())));
        Ok(pattern)
    }

    fn made(&self) -> &Result<Compiled, String> {
        let p = &*self.0;
        let compile = || {
            let end = |all: fn(&Translated) -> String| {
                let any: Vec<_> = p.parts.iter().map(all).collect();
                self.starts().then(|| any.join("|"))
            };
            if !p.list {
                let end = end(|p| p.at_end());
                return Compiled::new(&p.parts[0].re, self.reach(), end.as_deref());
            }
            // `a)|(b` is only right as a part of something else
            for (one, part) in items(&p.text).iter().zip(&p.parts) {
                let built = RegexBuilder::new(&part.re).size_limit(MAX_SIZE).build();
                built.map_err(|e| format!("{}: {e}", super::quoted(one)))?;
            }
            let any = p.parts.iter().map(|part| format!("(?:{})", part.re));
            let end = end(|p| format!("(?:{})", p.at_end()));
            let any = any.collect::<Vec<_>>().join("|");
            Compiled::new(&any, self.reach(), end.as_deref())
        };
        let made = p.made.get_or_init(|| {
            let (compiled, size) = match compile() {
                Ok((c, size)) => (Ok(c), size),
                Err(e) => (Err(e), 2 * MAX_SIZE),
            };
            let counted = POOL.with_borrow(|p| p.size.clone());
            counted.fetch_add(size, Ordering::Relaxed);
            Made {
                compiled,
                size,
                counted,
            }
        });
        &made.compiled
    }

    /// Compiles it: an error is what is wrong with it, or `too_much`. A config is checked when
    /// it is loaded, before anything is matched.
    pub fn check(&self) -> Result<(), String> {
        if UNUSED.load(Ordering::Relaxed) {
            return Ok(());
        }
        if !over() {
            self.made().as_ref().map_err(String::clone)?;
        }
        if over() { Err(too_much()) } else { Ok(()) }
    }

    /// It is compiled here if it wasn't checked. One that can't be, which `check` would have
    /// said, matches nothing.
    fn compiled(&self) -> Option<&Compiled> {
        let made = self.made().as_ref();
        debug_assert!(made.is_ok(), "{} was not checked", self.text());
        made.ok()
    }

    /// Any one of several, separated by commas: `check.*,verify[A-Z]{1,2}`. A comma in brackets
    /// or after a `\` belongs to the pattern it is in.
    pub fn any(list: &str) -> Result<Pattern, String> {
        Pattern::shared(list, true, || {
            let one = |p| translate(p).map_err(|e| format!("{}: {e}", super::quoted(p)));
            items(list).into_iter().map(one).collect()
        })
    }

    pub fn text(&self) -> &str {
        &self.0.text
    }

    /// `matches` for an option of `rule`; `None` where that is too much work.
    pub fn ask(&self, rule: &'static str, s: &str) -> Option<bool> {
        ask(rule, self.0.number, true, s, self.work(s.len()), || {
            self.matches(s)
        })
    }

    /// Whether the whole of `s` matches: Groovy's `s ==~ pattern`.
    pub fn matches(&self, s: &str) -> bool {
        self.compiled().is_some_and(|c| match &c.at_end {
            Some((whole, _)) if s.is_empty() => whole.is_match(s),
            _ => c.whole.is_match(s),
        })
    }

    /// Whether some part of `s` matches: Groovy's `s =~ pattern`.
    pub fn finds(&self, s: &str) -> bool {
        self.find_at(s, 0, true).is_some()
    }

    /// The first part of `s` from byte `from` on that matches. Finding it can take reading all
    /// of the rest of `s`. `last` is whether the whole text ends where `s` does.
    pub fn find_at(&self, s: &str, from: usize, last: bool) -> Option<std::ops::Range<usize>> {
        let c = self.compiled()?;
        let found = c.part.find_at(s, from)?;
        match &c.at_end {
            Some((_, part)) if last && found.start() == s.len() => part.find_at(s, s.len()),
            _ => Some(found),
        }
        .map(|m| m.range())
    }

    /// The most work a search of `chars` characters can take (`spend`).
    pub fn work(&self, chars: usize) -> usize {
        let work = self.compiled().map_or(0, |c| c.work);
        work.saturating_mul(chars.saturating_add(1))
    }

    pub fn reach(&self) -> Reach {
        let all = self.0.parts.iter().map(|p| p.reach);
        all.fold(Reach::Line, |a, b| if b > a { b } else { a })
    }

    /// Whether it has a `^` for each line.
    fn starts(&self) -> bool {
        self.0.parts.iter().any(|p| !p.starts.is_empty())
    }

    /// Whether it has a `^` or `$` for each line, which knows only `\n`, `\r` and `\r\n` here.
    pub fn by_lines(&self) -> bool {
        self.0.parts.iter().any(|p| p.ends || !p.starts.is_empty())
    }

    /// How long a match in `src` can be at most, as far as this can tell without looking for
    /// one, and as far as `spend` allows.
    pub fn longest(&self, src: &str) -> usize {
        self.compiled()
            .and_then(|c| c.longest.as_ref())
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
    /// For `re`, which regex-lite has read. This is a second reading of it, and one that takes
    /// a pattern for shorter than it is would let it read far more than it is charged for. So
    /// it is `None`, for no limit, with anything in it that isn't known here.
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
                    used += match e {
                        // as in `\b{start}`
                        'b' | 'B' | 'A' | 'z' if rest[used..].starts_with('{') => return None,
                        'b' | 'B' | 'A' | 'z' => {
                            rest = &rest[used..];
                            continue;
                        }
                        'x' | 'u' if rest[used..].starts_with('{') => rest[used..].find('}')? + 1,
                        'x' => 2,
                        'u' => 4,
                        'a' | 'd' | 'D' | 'f' | 'n' | 'r' | 's' | 'S' | 't' | 'w' | 'W' => 0,
                        e if e.is_ascii_punctuation() => 0,
                        _ => return None,
                    };
                }
                '*' | '+' | '?' | '{' => return None,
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
                    let (least, most) = match rest[1..end].split_once(',') {
                        Some((least, "")) => (least, None),
                        Some((least, most)) => (least, Some(most.parse().ok()?)),
                        None => (&rest[1..end], Some(rest[1..end].parse().ok()?)),
                    };
                    least.parse::<usize>().ok()?;
                    (end + 1, most)
                }
                _ => (0, Some(1)),
            };
            rest = &rest[used..];
            if used > 0 {
                rest = rest.strip_prefix('?').unwrap_or(rest);
            }
            if rest.starts_with(['*', '+', '?', '{']) {
                return None;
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

/// Java's line breaks that regex-lite's `(?m)` doesn't know.
pub const MORE_BREAKS: [char; 3] = ['\u{85}', '\u{2028}', '\u{2029}'];

/// What came last in a pattern that is read.
#[derive(Clone, Copy, PartialEq)]
enum Last {
    Quantifier,
    /// The `?` of `*?`.
    Lazy,
    /// `(?i)`, after which nothing can be repeated.
    Flags,
    /// `\R`, whose `\r\n` Java doesn't take apart when it counts.
    Break,
    Other,
}

/// The flags that change how a pattern is read. A group has those it starts with, and gives
/// back at its end those that `(?s)` changed in it.
#[derive(Clone, Copy, Default)]
struct Flags {
    /// `.` matches a line break.
    s: bool,
    /// `^` and `$` match at each line.
    m: bool,
    /// White space and comments stand for nothing. regex-lite is never told: they are left out.
    x: bool,
}

/// A character class while it is read.
#[derive(Clone, Copy)]
struct Class {
    /// Nothing was in it yet, so a `]` is that character.
    empty: bool,
    dash: Dash,
}

/// What a `-` in a character class is, by what came before it.
#[derive(Clone, Copy, PartialEq)]
enum Dash {
    /// That character: at the start, after a range and after an item such as `\w`.
    Sign,
    /// It makes a range, after a character.
    Range,
    /// The one of a range was just there, so this is where the range ends.
    End,
}

impl Class {
    /// The class with one more in it, which is a character or an item such as `\w`.
    fn with(self, item: bool) -> Result<Class, String> {
        let dash = match (self.dash, item) {
            (Dash::End, true) => return Err("a range in a character class ends in a class".into()),
            (Dash::Range | Dash::Sign, false) => Dash::Range,
            _ => Dash::Sign,
        };
        Ok(Class { empty: false, dash })
    }
}

/// A Java regular expression as one that regex-lite reads the same way.
#[derive(Debug)]
struct Translated {
    re: String,
    /// As far as its characters tell: one that may match a line break is taken to.
    reach: Reach,
    /// Where in `re` a `^` is for each line, and whether there is such a `$`.
    starts: Vec<usize>,
    ends: bool,
}

impl Translated {
    /// `re` with nothing that matches in place of a `^` for each line.
    fn at_end(&self) -> String {
        let mut re = self.re.clone();
        for &at in self.starts.iter().rev() {
            re.replace_range(at..=at, r"[^\s\S]");
        }
        re
    }
}

/// `s` without the white space and the comments that `(?x)` allows before the next character.
fn skip(s: &str) -> Result<&str, String> {
    let mut rest = s;
    loop {
        rest = rest.trim_start_matches(['\t', '\n', '\x0b', '\x0c', '\r', ' ']);
        let Some(comment) = rest.strip_prefix('#') else {
            return Ok(rest);
        };
        let end = |c| c == '\n' || c == '\r' || MORE_BREAKS.contains(&c);
        let end = comment.find(end).unwrap_or(comment.len());
        // Java quotes before it looks for comments
        if comment[..end].contains(r"\Q") {
            return Err(r"a `\Q` in a comment is not supported".into());
        }
        rest = &comment[end..];
    }
}

/// `java`, a Java regular expression, for regex-lite; an error says what in it isn't supported.
fn translate(java: &str) -> Result<Translated, String> {
    let mut to = Translated {
        re: String::with_capacity(java.len()),
        reach: Reach::Line,
        starts: Vec::new(),
        ends: false,
    };
    let mut rest = java;
    let mut class: Option<Class> = None;
    let mut last = Last::Other;
    let mut flags = Flags::default();
    let mut groups = Vec::new();
    let mut names = HashSet::new();
    loop {
        if flags.x {
            rest = skip(rest)?;
        }
        let Some(c) = rest.chars().next() else {
            break;
        };
        let after = &rest[c.len_utf8()..];
        let before = std::mem::replace(&mut last, Last::Other);
        let mut used = c.len_utf8();
        let out = &mut to.re;
        let mut lines = false;
        match (c, &mut class) {
            ('\\', _) => {
                let Some(e) = after.chars().next() else {
                    return Err("it ends in a `\\` that escapes nothing".into());
                };
                used += e.len_utf8();
                lines = !"bBAdwSEhVQz".contains(e) && (e.is_alphanumeric() || e < ' ');
                let set = |inside: &str| match class {
                    Some(_) => inside.to_string(),
                    None => format!("[{inside}]"),
                };
                match e {
                    'h' => *out += &set(HORIZONTAL),
                    'v' => *out += &set(VERTICAL),
                    'e' => *out += r"\x1b",
                    'H' if class.is_none() => *out += &format!("[^{HORIZONTAL}]"),
                    'V' if class.is_none() => *out += &format!("[^{VERTICAL}]"),
                    'R' if class.is_none() => {
                        *out += &format!(r"(?:\r\n|[{VERTICAL}])");
                        last = Last::Break;
                    }
                    'Q' if class.is_none() => {
                        let quoted = &after[1..];
                        let end = quoted.find(r"\E").unwrap_or(quoted.len());
                        if end == 0 {
                            return Err(r"a `\Q` with nothing to quote is not supported".into());
                        }
                        *out += &regex_lite::escape(&quoted[..end]);
                        lines = quoted[..end].contains(|c| c < ' ');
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
                    'x' | 'u' => {
                        let digits = match (e, after[1..].strip_prefix('{')) {
                            ('x', Some(code)) => {
                                let end = code.find('}').ok_or("a `{` without its `}`")?;
                                used += end + 2;
                                &code[..end]
                            }
                            _ => {
                                let n = if e == 'x' { 2 } else { 4 };
                                used += n;
                                after.get(1..1 + n).unwrap_or("")
                            }
                        };
                        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                            return Err(format!("a `\\{e}` without its hexadecimal digits"));
                        }
                        *out += &format!(r"\x{{{digits}}}");
                    }
                    'a' | 'd' | 'D' | 'f' | 'n' | 'r' | 's' | 'S' | 't' | 'w' | 'W' => {
                        out.push('\\');
                        out.push(e);
                    }
                    'A' | 'b' | 'B' | 'z' if class.is_none() => {
                        out.push('\\');
                        out.push(e);
                        if e == 'z' {
                            to.reach = Reach::End;
                        }
                    }
                    e if e.is_ascii_alphanumeric() => {
                        return Err(format!("`\\{e}` is not supported"));
                    }
                    // `\<` is a word boundary to regex-lite
                    e if e.is_ascii_punctuation() && !matches!(e, '<' | '>') => {
                        out.push('\\');
                        out.push(e);
                    }
                    e => out.push(e),
                }
                if let Some(class) = &mut class {
                    *class = class.with("dDsSwWhv".contains(e))?;
                    let next = &rest[used..];
                    if e == 'v' && if flags.x { skip(next)? } else { next }.starts_with('-') {
                        return Err(
                            r"a `-` after `\v` in a character class is not supported".into()
                        );
                    }
                }
            }
            ('[', None) => {
                class = Some(Class {
                    empty: true,
                    dash: Dash::Sign,
                });
                out.push('[');
                if after.starts_with('^') {
                    out.push('^');
                    used += 1;
                    lines = true;
                }
            }
            ('[', Some(_)) => {
                return Err(
                    "a `[` inside a character class is not supported; write `\\[` for the character"
                        .into(),
                );
            }
            (']', Some(Class { empty: false, .. })) => {
                class = None;
                out.push(']');
            }
            (c, Some(class)) => {
                let next = if flags.x { skip(after)? } else { after };
                if c == '&' && next.starts_with('&') {
                    return Err("`&&` in a character class is not supported".into());
                }
                if c == '-' && class.dash == Dash::Range && !next.starts_with(']') {
                    out.push(c);
                    class.dash = Dash::End;
                } else if c == '-' && after.len() != next.len() && next.starts_with(']') {
                    return Err("white space between `-` and `]` is not supported".into());
                } else {
                    // these mean something else to regex-lite in some places
                    if matches!(c, ']' | '^' | '&' | '~' | '-') {
                        out.push('\\');
                    }
                    out.push(c);
                    lines = c < ' ';
                    *class = class.with(false)?;
                }
            }
            ('(', None) if after.starts_with('?') => {
                let named = &after[1..];
                if let Some(look) = ["=", "!", "<=", "<!"]
                    .iter()
                    .find(|l| named.starts_with(**l))
                {
                    return Err(format!(
                        "lookahead and lookbehind (`(?{look}`) are not supported"
                    ));
                }
                if named.starts_with('>') {
                    return Err("an atomic group (`(?>`) is not supported".into());
                }
                if let Some(name) = named.strip_prefix('<') {
                    let end = name.find('>').ok_or("a `(?<` without its `>`")?;
                    let name = &name[..end];
                    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
                        || !name.bytes().all(|b| b.is_ascii_alphanumeric())
                    {
                        return Err("a group's name must be letters and digits".into());
                    }
                    if !names.insert(name) {
                        return Err(format!("two groups with the name `{name}`"));
                    }
                    groups.push(flags);
                    *out += "(?:";
                    used += 1 + 1 + end + 1;
                } else {
                    let end = named.find([')', ':']).unwrap_or(named.len());
                    let all = &named[..end];
                    if let Some(f) = all.chars().find(|f| !"imsx-".contains(*f)) {
                        return Err(format!("the flag `{f}` is not supported"));
                    }
                    let (on, off) = all.split_once('-').unwrap_or((all, ""));
                    if off.contains('-') {
                        return Err("a second `-` in the flags of a group".into());
                    }
                    let own = named[end..].starts_with(':');
                    if own {
                        groups.push(flags);
                    }
                    let is = |f: char, was: bool| (was || on.contains(f)) && !off.contains(f);
                    flags = Flags {
                        s: is('s', flags.s),
                        m: is('m', flags.m),
                        x: is('x', flags.x),
                    };
                    let mut set = String::new();
                    set.extend(['i', 'm', 's'].iter().filter(|f| on.contains(**f)));
                    if off.contains(['i', 'm', 's']) {
                        // one that is in both is off
                        set.retain(|f| !off.contains(f));
                        set.push('-');
                        set.extend(['i', 'm', 's'].iter().filter(|f| off.contains(**f)));
                    }
                    if own {
                        *out += &format!("(?{set}:");
                    } else {
                        if !named[end..].starts_with(')') {
                            return Err("a `(?` without its `)`".into());
                        }
                        if !set.is_empty() {
                            *out += &format!("(?{set})");
                        }
                        last = Last::Flags;
                    }
                    used += 1 + end + 1;
                }
            }
            ('(', None) => {
                if flags.x && skip(after)?.starts_with('?') {
                    return Err("white space between `(` and `?` is not supported".into());
                }
                groups.push(flags);
                // regex-lite would keep where each group matched, for each state of the pattern
                *out += "(?:";
            }
            (')', None) => {
                flags = groups.pop().unwrap_or(flags);
                out.push(c);
            }
            ('+', None) if before == Last::Quantifier => {
                return Err("a possessive quantifier (`*+`, `++`, `?+`) is not supported".into());
            }
            ('?', None) if before == Last::Quantifier => {
                out.push(c);
                last = Last::Lazy;
            }
            ('{', None) if before == Last::Break => {
                return Err(r"a `{` after `\R` is not supported; write `(?:\r?\n){2}`".into());
            }
            // regex-lite takes `a{1}{0,}` and `a{1}?*`, and repeats what is already repeated
            ('*' | '+' | '?' | '{', None) if !matches!(before, Last::Other | Last::Break) => {
                return Err(format!(
                    "the `{c}` after another quantifier or after flags, as in `a{{2}}*`, has nothing to repeat"
                ));
            }
            ('*' | '+' | '?', None) => {
                out.push(c);
                last = Last::Quantifier;
            }
            ('{', None) => {
                let end = after.find('}').ok_or("a `{` without its `}`")?;
                let (least, most) = after[..end].split_once(',').unwrap_or((&after[..end], ""));
                let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
                if least.is_empty() || !digits(least) || !digits(most) {
                    return Err("a `{` that isn't as in `{2}`, `{2,}` or `{2,3}`".into());
                }
                *out += &rest[..end + 2];
                used += end + 1;
                last = Last::Quantifier;
            }
            ('.', None) if !flags.s => *out += r"[^\n\r\x{85}\x{2028}\x{2029}]",
            (c, None) => {
                match c {
                    '^' if flags.m => to.starts.push(out.len()),
                    '$' if flags.m => to.ends = true,
                    '$' => to.reach = Reach::End,
                    '.' => lines = true,
                    c => lines = c < ' ',
                }
                out.push(c);
            }
        }
        if lines && to.reach == Reach::Line {
            to.reach = Reach::Lines;
        }
        rest = &rest[used..];
    }
    Ok(to)
}

/// CodeNarc's comma-separated names, in which `*` matches any run of characters, `?` any
/// one, and neither a `/`; `**` matches that too.
#[derive(Clone, Debug)]
pub struct Names {
    text: String,
    number: usize,
    names: Vec<Vec<Part>>,
    /// How many parts the names have together, and one for each name.
    length: usize,
}

impl PartialEq for Names {
    fn eq(&self, other: &Names) -> bool {
        self.text == other.text
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Char(char),
    One,
    Run,
    Deep,
}

impl Names {
    /// `matches` for an option of `rule`; `None` where that is too much work.
    pub fn ask(&self, rule: &'static str, s: &str) -> Option<bool> {
        ask(rule, self.number, true, s, self.work(s.len()), || {
            self.matches(s)
        })
    }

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
            number: number(),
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
pub mod tests {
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
            let is = Longest::new(&translate(re).unwrap().re).map_or(all, |l| l.of(&src));
            assert_eq!(is, want, "{re}");
        }
    }

    /// The pattern `java`, compiled, whatever the others in use take.
    fn compiled(java: &str) -> Result<Pattern, String> {
        let p = Pattern::new(java)?;
        p.made().as_ref().map_err(String::clone)?;
        Ok(p)
    }

    /// Patterns made of small parts, the same ones each time. Those that aren't supported
    /// are left out.
    pub fn made(count: usize) -> Vec<Pattern> {
        let mut state = 1u64;
        let mut below = move |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % n
        };
        let atoms = [
            "a", "b", "=", "1", " ", ".", r"\s", r"\S", r"\w", r"\W", r"\n", r"\x61", r"\x{62}",
            r"\u0061", r"\.", "[ab]", "[^b]", r"[^\]a]", r"[\s=]", "[^a-z]", "[]a]", "[^]b]", "^",
            "$", r"\b", r"\B", r"\A", r"\z", r"\Q*{\E", r"\R", r"\H", "\u{e9}", "}", "]", "-",
        ];
        let quantifiers = [
            "*", "+", "?", "{1}", "{2}", "{0,}", "{1,}", "{0,3}", "{2,3}", "{ 2 }", "{0, }", "{,2}",
        ];
        let open = [
            "(", "(?:", "(?i:", "(?s:", "(?x:", "(?<n>", "(?m)(", "(?-s:",
        ];
        let flags = ["(?i)", "(?s)", "(?m)", "(?x)", "(?ms)", "(?s-i)"];
        let mut all = Vec::new();
        while all.len() < count {
            let mut re = String::new();
            if below(4) == 0 {
                re += flags[below(flags.len())];
            }
            let mut depth = 0;
            for _ in 0..=below(9) {
                match below(12) {
                    0 | 1 => {
                        re += open[below(open.len())];
                        re += atoms[below(atoms.len())];
                        depth += 1;
                    }
                    2 => re += "|",
                    3 | 4 if depth > 0 => {
                        re += ")";
                        depth -= 1;
                    }
                    _ => re += atoms[below(atoms.len())],
                }
                if below(2) == 0 {
                    re += quantifiers[below(quantifiers.len())];
                    if below(4) == 0 {
                        re += "?";
                    }
                    if below(12) == 0 {
                        re += quantifiers[below(quantifiers.len())];
                    }
                }
            }
            re += &")".repeat(depth);
            if below(3) == 0 {
                re += "|a";
            }
            all.extend(compiled(&re));
        }
        all
    }

    #[test]
    fn no_match_is_longer_than_the_limit_for_it() {
        let texts = ["ab\n  a=1\nbba", "aaab b\r\n\n]}1", "\u{e9}*{a.AB-\n\na"];
        let mut limited = 0;
        for re in made(3_000) {
            for src in texts {
                start();
                let most = re.longest(src);
                limited += usize::from(most < src.len());
                // whatever the pattern would rather take, each part that it can match
                let ends: Vec<usize> = src.char_indices().map(|(i, _)| i).collect();
                for (n, &from) in ends.iter().enumerate() {
                    for &to in ends[n..].iter().chain([&src.len()]) {
                        let part = &src[from..to];
                        assert!(
                            part.chars().count() <= most || !re.matches(part),
                            "{} matches {part:?}, over {most}",
                            re.text()
                        );
                    }
                }
            }
        }
        // the limits do tell something
        assert!(limited > 1_000, "{limited}");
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

    /// What java.util.regex of Java 21 finds first, and whether the whole text matches.
    #[test]
    fn patterns_find_what_java_finds() {
        for (re, text, first, whole) in [
            // white space and comments
            ("(?x)a # [note\n\\h b", "a\tb", Some((0, 3)), true),
            (r"(?x)\Qa = b\E", "a = b", Some((0, 5)), true),
            (r"(?x)\Qa = b\E", "a=b", None, false),
            (r"(?x)\Q#\Eb", "#b", Some((0, 2)), true),
            (r"(?x)a\ b", "a b", Some((0, 3)), true),
            ("(?x)a\\\nb", "a\nb", Some((0, 3)), true),
            ("(?x)a #c\rb", "ab", Some((0, 2)), true),
            ("(?x)a\u{2003}b", "ab", None, false),
            ("(?x)a+ ?", "aaa", Some((0, 1)), true),
            ("(?x)a {2}", "aaaa", Some((0, 2)), false),
            ("(?x)[a - c]", "b", Some((0, 1)), true),
            ("(?x)[a - c]", "-", None, false),
            ("(?x)[a#b\n]c", "bc", None, false),
            ("(?x)[ ^a]", "^", Some((0, 1)), true),
            ("(?x)[ ]a]", "a", Some((0, 1)), true),
            ("(?-x)(?x: a )b", "ab", Some((0, 2)), true),
            ("(?x-x) a", "a", None, false),
            // line breaks
            ("x.y", "x\u{2028}y", None, false),
            ("x.y", "x\u{85}y", None, false),
            ("x.y", "x\u{b}y", Some((0, 3)), true),
            ("(?s)x.y", "x\u{2028}y", Some((0, 3)), true),
            ("(?m)(?-m)a$", "x=a\nb = 1", None, false),
            ("(?m)(?-m)a$", "x=a", Some((2, 3)), false),
            ("(?m)^$", "a\n", None, false),
            ("(?m)^$", "", None, false),
            ("(?m)^$", "a\n\nb", Some((2, 2)), false),
            (r"(?m)^\s*$", "a\n", None, false),
            ("b|(?m)^|$", "", Some((0, 0)), true),
            // classes
            (r"[]\h]", "]", Some((0, 1)), true),
            (r"[]\h]", " ", Some((0, 1)), true),
            ("[^]a]", "]", None, false),
            ("[a-z-9]", "-", Some((0, 1)), true),
            ("[a-z-9]", "5", None, false),
            ("[+--]", ",", Some((0, 1)), true),
            ("[--a]", "5", Some((0, 1)), true),
            ("[a-c-e]", "d", None, false),
            // flags
            ("(a(?i)b)c", "aBC", None, false),
            ("a|(?i)b|c", "C", Some((0, 1)), true),
            ("(?ii-)a", "A", Some((0, 1)), true),
            ("(?)a", "a", Some((0, 1)), true),
        ] {
            let p = compiled(re).unwrap_or_else(|e| panic!("{re}: {e}"));
            let found = p.find_at(text, 0, true);
            // in characters
            let at = |i: usize| text[..i].chars().count();
            let found = found.map(|m| (at(m.start), at(m.end)));
            assert_eq!(
                (found, p.matches(text)),
                (first, whole),
                "{re:?} on {text:?}"
            );
            assert_eq!(p.finds(text), first.is_some(), "{re:?} on {text:?}");
        }
    }

    #[test]
    fn what_is_not_supported_is_an_error_that_says_so() {
        for (re, why) in [
            ("(?x)a #\\Q c\nb", r"a `\Q` in a comment"),
            (r"a+\Q\E+", r"a `\Q` with nothing to quote"),
            ("(?x)( ?i)a", "white space between `(` and `?`"),
            ("(?x)[a- ]", "white space between `-` and `]`"),
            ("(?x)[a& &b]", "`&&` in a character class"),
            ("(?x)a+ +", "a possessive quantifier"),
            (r"[\v-a]", r"a `-` after `\v`"),
            (r"[a-\h]", "a range in a character class ends in a class"),
            (r"\R{2}", r"a `{` after `\R`"),
            ("a{ 2 }", "a `{` that isn't as in"),
            ("a{,2}", "a `{` that isn't as in"),
            (r"\b{start}a", "a `{` that isn't as in"),
            ("a(?i)*", "nothing to repeat"),
            (r"\x4", r"a `\x` without its hexadecimal digits"),
            (r"\u{41}", r"a `\u` without its hexadecimal digits"),
            ("(?<n_1>a)", "a group's name"),
            ("(?<n", "a `(?<` without its `>`"),
            ("(?<a>x)|(?<a>y)", "two groups with the name `a`"),
            ("(*a)", "repetition operator must be applied"),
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
            ("a[^b]{1}{0,}b|a", "nothing to repeat"),
            ("a[^b]{1}?*b|a", "nothing to repeat"),
            ("a*??", "nothing to repeat"),
            ("a+?+", "nothing to repeat"),
            ("(?x)a{1} {0,}", "nothing to repeat"),
            ("*a", "repetition operator must be applied"),
            ("(a", "open group"),
            ("[a", "class"),
            ("a\\", "escapes nothing"),
            ("a{2", "a `{` without its `}`"),
        ] {
            let e = compiled(re).expect_err(re);
            assert!(e.contains(why), "{re}: {e}");
        }
        assert!(Pattern::new(&"a".repeat(MAX_PATTERN + 1)).is_err());
        // a pattern that would need gigabytes is refused, not built
        assert!(compiled("((a{1000}){1000}){1000}").is_err());
    }

    /// What a pattern takes once it was matched with, on one thread, is at most five times what
    /// is counted for it (`MOST_MEMORY`). regex-lite keeps two tables, of the states times the
    /// groups, so a config of 3 KB took 300 MB where the groups were capturing.
    #[test]
    fn the_memory_of_a_pattern_is_bounded_by_what_is_counted() {
        let many = |unit: &str, n| unit.repeat(n);
        let names: String = (0..1_000).map(|n| format!("(?<n{n}>)")).collect();
        for re in [
            many("()", 1_500) + "a{2000}b0",
            names + "a{2000}b0",
            many("(", 40) + "a{2000}" + &many(")", 40),
            many("a|", 3_000),
            many("|", 5_000),
            many("(a|b*)*", 400),
            many("[a-cx-z]", 1_200),
            many("(?m)^", 700),
            "a{2000}".into(),
            "a".into(),
        ] {
            let before = crate::memory::live();
            let p = match compiled(&re) {
                Ok(p) => p,
                Err(e) => panic!("{}: {e}", &re[..20.min(re.len())]),
            };
            p.finds("a = 1");
            p.matches("a = 1");
            p.finds("");
            p.matches("");
            let took = (crate::memory::live() - before).unsigned_abs();
            let counted = p.0.made.get().unwrap().size;
            // 4 KB for what every pattern has, however short
            assert!(
                took <= 5 * counted + 4096,
                "{}: {took} bytes, {counted} counted",
                &re[..20.min(re.len())]
            );
        }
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
