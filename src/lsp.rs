//! `--lsp`: a Language Server Protocol server on stdin/stdout, for editors and coding agents.
//! It formats, range-formats, publishes parse errors and lint violations, and offers the
//! `--lint --fix` fixes as code actions, each exactly as the CLI would for the same text and
//! file path (`--stdin --stdin-filepath`, `--lines`, `--lint`, `--syntax`, `--lint --fix`).
//! It also finds the definition, the uses and the help of a Jenkins shared library step (`nav`).
//!
//! JSON-RPC 2.0 with `Content-Length` framing, one message at a time; logs go to stderr. The
//! document text comes only from the client; the file path in its `file:` URI is used only to
//! find the config, to pick the Jenkins, Gradle and Spock rules, and to find the other files of
//! its project, which are read for the rules and definitions that need them. Nothing is written to
//! disk and nothing is run. The config is looked up afresh for every request and every
//! diagnostics run, so an edited `.groovyfmt.toml` applies from the next one.

use crate::baseline::Baseline;
use crate::config::{Config, Kept, Resolver};
use crate::equiv::non_whitespace;
use crate::fix::{self, Fix};
use crate::format::{Outcome, format};
use crate::json::{self, Value};
use crate::report::string as js;
use crate::walk::par_map;
use crate::{MAX_FILE_BYTES, lint, nav, syntax};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, sync_channel};

/// A message body larger than this is skipped unread. A 10 MB document escaped as JSON fits.
const MAX_MESSAGE: usize = 64 << 20;
/// Header lines are short; this bounds the memory a stream without line breaks can take.
const MAX_HEADER_LINE: u64 = 4096;
const MAX_HEADERS: usize = 32;
/// Quick fixes offered per code action request; each one re-lints the file.
const MAX_QUICK_FIXES: usize = 10;

/// Files parsed for one `textDocument/references` request, which nothing can interrupt.
const MAX_FILES_PARSED: usize = 2_000;

/// Bytes of a step's help shown in a hover.
const MAX_HELP: usize = 16 * 1024;

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INTERNAL_ERROR: i32 = -32603;
const SERVER_NOT_INITIALIZED: i32 = -32002;
const CONTENT_MODIFIED: i32 = -32801;
const REQUEST_FAILED: i32 = -32803;

const FIX_ALL: &str = "source.fixAll.groovyfmt";
/// Only a quick fix, and no part of "fix all", which editors run on save: a variable that was just
/// declared has no use yet.
const NOT_ON_SAVE: &str = "UnusedVariable";

#[derive(Debug, PartialEq)]
enum Frame {
    Body(Vec<u8>),
    /// Over `MAX_MESSAGE`; its bytes were read and dropped.
    TooLarge,
}

/// The next message: `Ok(None)` at a clean end of input, `Err` when the framing is broken,
/// after which the stream can't be trusted to line up again.
fn read_frame(r: &mut impl BufRead) -> Result<Option<Frame>, String> {
    let mut len = None;
    let mut line = Vec::new();
    for n in 0.. {
        if n > MAX_HEADERS {
            return Err("too many header lines".into());
        }
        line.clear();
        r.by_ref()
            .take(MAX_HEADER_LINE)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if line.is_empty() && n == 0 {
            return Ok(None);
        }
        if line.last() != Some(&b'\n') {
            return Err("header line too long, or input ended inside the headers".into());
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            break;
        }
        let Some((name, value)) = text.split_once(':') else {
            return Err(format!("bad header line `{}`", text.escape_debug()));
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            len = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| format!("bad Content-Length `{}`", value.escape_debug()))?,
            );
        }
    }
    let len = len.ok_or("missing Content-Length")?;
    if len > MAX_MESSAGE {
        let read = std::io::copy(&mut r.by_ref().take(len as u64), &mut std::io::sink())
            .map_err(|e| e.to_string())?;
        return if read == len as u64 {
            Ok(Some(Frame::TooLarge))
        } else {
            Err("input ended inside a message".into())
        };
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)
        .map_err(|_| "input ended inside a message".to_string())?;
    Ok(Some(Frame::Body(body)))
}

fn log(msg: &str) {
    eprintln!("groovyfmt --lsp: {}", crate::printable(msg));
}

fn send(body: &str) {
    let mut out = std::io::stdout().lock();
    let sent =
        write!(out, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|_| out.flush());
    if let Err(e) = sent {
        log(&format!("writing to the client: {e}"));
        std::process::exit(1);
    }
}

/// The path of a `file:` URI: `file:///p` or `file://localhost/p`, percent-decoded. `None`
/// for any other scheme, a remote host, or a malformed escape.
fn uri_path(uri: &str) -> Option<PathBuf> {
    let scheme = uri.get(..7)?;
    if !scheme.eq_ignore_ascii_case("file://") {
        return None;
    }
    let rest = uri[7..].split(['?', '#']).next()?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut it = path.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            let hex = std::str::from_utf8(&hex).ok()?;
            bytes.push(
                u8::from_str_radix(hex, 16)
                    .ok()
                    .filter(|_| hex.bytes().all(|c| c.is_ascii_hexdigit()))?,
            );
        } else {
            bytes.push(b);
        }
    }
    if bytes.contains(&0) {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
    #[cfg(not(unix))]
    {
        let s = String::from_utf8(bytes).ok()?;
        // `/C:/x` names `C:/x`
        let drive =
            s.len() >= 3 && s.as_bytes()[2] == b':' && s.as_bytes()[1].is_ascii_alphabetic();
        Some(PathBuf::from(if drive { &s[1..] } else { &s[..] }))
    }
}

/// The `file:` URI of an absolute path, which `uri_path` reads back.
fn path_uri(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str());
    #[cfg(not(unix))]
    let path = format!("/{}", path.to_string_lossy().replace('\\', "/"));
    #[cfg(not(unix))]
    let bytes = path.as_bytes();
    let mut out = String::from("file://");
    for &b in bytes {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Positions in one text, between byte offsets, groovyfmt's (line, column) (1-based, lines
/// end at `\n`, columns count characters) and LSP's (0-based, lines end at `\n`, `\r\n` or
/// `\r`, characters counted in UTF-16 or UTF-8 code units as negotiated).
struct Lines<'a> {
    text: &'a str,
    /// Where each `\n`-terminated line starts.
    nl: Vec<usize>,
    /// Where each LSP line starts.
    lsp: Vec<usize>,
    utf8: bool,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str, utf8: bool) -> Lines<'a> {
        let b = text.as_bytes();
        let nl = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let lsp = std::iter::once(0)
            .chain(b.iter().enumerate().filter_map(|(i, &c)| {
                let ends = c == b'\n' || (c == b'\r' && b.get(i + 1) != Some(&b'\n'));
                ends.then_some(i + 1)
            }))
            .collect();
        Lines {
            text,
            nl,
            lsp,
            utf8,
        }
    }

    fn units(&self, s: &str) -> usize {
        if self.utf8 {
            s.len()
        } else {
            s.encode_utf16().count()
        }
    }

    /// The offset of a groovyfmt position, clamped to its line.
    fn offset(&self, line: usize, col: usize) -> usize {
        let Some(&start) = self.nl.get(line.saturating_sub(1)) else {
            return self.text.len();
        };
        // line 1's columns don't count a BOM (`chars_before`)
        let start = match line {
            1 if self.text.starts_with('\u{feff}') => 3,
            _ => start,
        };
        let end = self.nl.get(line).map_or(self.text.len(), |n| n - 1);
        self.text[start..end]
            .char_indices()
            .nth(col.saturating_sub(1))
            .map_or(end, |(i, _)| start + i)
    }

    /// Where each line `format_lines` counts starts: `nl`, but a classic Mac file's lone
    /// `\r`s are line breaks to it, as to LSP.
    fn rows(&self) -> &[usize] {
        if self.text.contains('\n') {
            &self.nl
        } else {
            &self.lsp
        }
    }

    /// The 1-based `format_lines` line holding `offset`.
    fn line_of(&self, offset: usize) -> usize {
        self.rows().partition_point(|&s| s <= offset)
    }

    /// The LSP position of `offset`, a char boundary, as JSON.
    fn pos(&self, offset: usize) -> String {
        let line = self.lsp.partition_point(|&s| s <= offset) - 1;
        let mut seg = &self.text[self.lsp[line]..offset];
        // inside a `\r\n`: the end of the line
        if self.text[offset..].starts_with('\n') {
            seg = seg.strip_suffix('\r').unwrap_or(seg);
        }
        format!("{{\"line\":{line},\"character\":{}}}", self.units(seg))
    }

    fn range(&self, start: usize, end: usize) -> String {
        format!(
            "{{\"start\":{},\"end\":{}}}",
            self.pos(start),
            self.pos(end)
        )
    }

    /// The offset of an LSP position; past the end of a line is its end, past the last line
    /// the end of the text.
    fn offset_of(&self, p: &Value) -> Option<usize> {
        let (line, ch) = (
            p.get("line").u32()? as usize,
            p.get("character").u32()? as usize,
        );
        let Some(&start) = self.lsp.get(line) else {
            return Some(self.text.len());
        };
        let end = self.lsp.get(line + 1).map_or(self.text.len(), |&n| {
            n - if self.text[..n].ends_with("\r\n") {
                2
            } else {
                1
            }
        });
        let mut u = 0;
        for (i, c) in self.text[start..end].char_indices() {
            if u >= ch {
                return Some(start + i);
            }
            u += if self.utf8 {
                c.len_utf8()
            } else {
                c.len_utf16()
            };
        }
        Some(end)
    }
}

/// One edit turning `old` into `new`, as a JSON array of TextEdits: the lines from the first
/// that differs to the last that differs are replaced, so the cursor and folds elsewhere stay.
fn edits(lines: &Lines, new: &str) -> String {
    let old = lines.text;
    let (a, b): (Vec<&str>, Vec<&str>) = (
        old.split_inclusive('\n').collect(),
        new.split_inclusive('\n').collect(),
    );
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let start: usize = a[..pre].iter().map(|l| l.len()).sum();
    let end = old.len() - a[a.len() - suf..].iter().map(|l| l.len()).sum::<usize>();
    let text = b[pre..b.len() - suf].concat();
    format!(
        "[{{\"range\":{},\"newText\":{}}}]",
        lines.range(start, end),
        js(&text)
    )
}

/// A WorkspaceEdit turning the document at `uri` (a JSON string) into `new`.
fn workspace_edit(uri: &str, lines: &Lines, new: &str) -> String {
    format!("{{\"changes\":{{{uri}:{}}}}}", edits(lines, new))
}

struct Doc {
    path: PathBuf,
    text: String,
    /// As the client sent it, a JSON integer.
    version: Option<String>,
    /// What linting it found, and with which config.
    found: RefCell<Option<(Arc<Config>, Rc<Found>)>>,
}

type Found = Result<Vec<lint::Violation>, &'static str>;

/// A shared library step that a request is about.
struct Step<'a> {
    doc: &'a Doc,
    target: nav::Target,
    /// The files that define it.
    files: Vec<PathBuf>,
}

/// The text of the file at `path`; none if it can't be read.
fn read_text(path: &Path) -> String {
    let text = crate::fileio::read(path).ok().and_then(Result::ok);
    text.unwrap_or_default()
}

/// The text of a step's help file, up to `MAX_HELP` bytes; `None` if there is none in the
/// project of the calling file `from`. `fileio::read` takes only Groovy files.
fn help(from: &Path, path: &Path) -> Option<String> {
    let regular = |m: std::io::Result<std::fs::Metadata>| m.is_ok_and(|m| m.is_file());
    // before the open, which waits for a writer if this is a named pipe, and again on the
    // file that was opened
    if !regular(std::fs::metadata(path)) || !lint::in_project(from, path) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    if !regular(file.metadata()) {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_HELP as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let cut = bytes.len() > MAX_HELP;
    if cut {
        // not inside a character
        let mut end = MAX_HELP;
        while end > 0 && bytes[end] & 0xC0 == 0x80 {
            end -= 1;
        }
        bytes.truncate(end);
    }
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim();
    (!text.is_empty()).then(|| format!("{text}{}", if cut { "..." } else { "" }))
}

/// The `spans` of `text` as JSON Locations.
fn locations(uri: &str, text: &str, spans: &[Range<usize>], utf8: bool) -> Vec<String> {
    let lines = Lines::new(text, utf8);
    spans
        .iter()
        .map(|s| {
            format!(
                "{{\"uri\":{},\"range\":{}}}",
                js(uri),
                lines.range(s.start, s.end)
            )
        })
        .collect()
}

/// What applies to a document.
enum Setup {
    /// Excluded by the config, or over the size cap: no diagnostics, no edits.
    Off,
    Cfg(Arc<Config>),
    /// A config file that applies could not be read.
    Broken(String),
}

struct Server {
    fixed: Option<Config>,
    indent: Option<usize>,
    initialized: bool,
    shutdown: bool,
    utf8: bool,
    /// Open `file:` documents by URI.
    docs: HashMap<String, Doc>,
    /// The projects' other files, as on the command line; read again after a save or a
    /// change the client watched
    projects: lint::Projects,
    /// Each baseline file, with its `Stamp` when read: parsed again only when it changed
    baselines: RefCell<HashMap<PathBuf, (lint::Stamp, Arc<Baseline>)>>,
    /// The configs read, each again only when it changed
    configs: RefCell<Kept>,
    /// What the client was told of configurations for npm-groovy-lint, each once
    told: RefCell<HashSet<String>>,
    /// The client asks for a code action's edit when the user picks it (`codeAction/resolve`)
    resolves: bool,
}

type Reply = Result<String, (i32, String)>;
/// A document's text after a fix, or why there is none.
type Fixed = Result<String, &'static str>;

/// The DiagnosticSeverity of `v`, a violation of a rule `cfg` enables.
fn severity(cfg: &Config, v: &lint::Violation) -> u8 {
    cfg.severity(v.rule)
        .unwrap_or(lint::Severity::Warning)
        .lsp()
}

impl Server {
    fn new(fixed: Option<Config>, indent: Option<usize>) -> Server {
        Server {
            projects: lint::Projects::new(fixed.clone()),
            fixed,
            indent,
            initialized: false,
            shutdown: false,
            utf8: false,
            docs: HashMap::new(),
            baselines: RefCell::default(),
            configs: RefCell::default(),
            told: RefCell::default(),
            resolves: false,
        }
    }

    fn setup(&self, doc: &Doc) -> Setup {
        if doc.text.len() as u64 > MAX_FILE_BYTES {
            return Setup::Off;
        }
        // a fresh resolver looks for the configs above the file each time (a few stats), and
        // `Kept` for changes to them, so an edited or a new one applies without file watching
        let mut res = Resolver::new(self.fixed.clone(), self.indent);
        res.kept = Some(self.configs.take());
        let setup = match res.excluded(&doc.path).and_then(|ex| {
            if ex {
                Ok(None)
            } else {
                res.of(&doc.path).map(Some)
            }
        }) {
            Ok(None) => Setup::Off,
            Ok(Some(c)) => Setup::Cfg(c),
            Err(e) => Setup::Broken(e),
        };
        self.configs.replace(res.kept.take().unwrap_or_default());
        setup
    }

    /// The config's baseline as it is on disk now, and the document's path in it.
    fn baseline_of(
        &self,
        doc: &Doc,
        cfg: &Config,
    ) -> Result<Option<(Arc<Baseline>, String)>, String> {
        let Some(f) = crate::baseline::file_for(cfg, None)? else {
            return Ok(None);
        };
        let Some(rel) = crate::baseline::name_in(&doc.path, &f) else {
            return Ok(None);
        };
        // before the read, so a change after it is seen the next time
        let now = lint::stamp(&f);
        let mut known = self.baselines.borrow_mut();
        if let Some((then, b)) = known.get(&f)
            && now.as_ref() == Some(then)
        {
            return Ok(Some((b.clone(), rel)));
        }
        let b = Arc::new(Baseline::load(&f)?);
        if let Some(now) = now {
            known.insert(f, (now, b.clone()));
        }
        Ok(Some((b, rel)))
    }

    /// What `doc` reports under `cfg`. A client asks for the actions after each change, and
    /// with a config whose patterns take seconds that must not cost another lint.
    fn found(&self, doc: &Doc, cfg: &Arc<Config>) -> Rc<Found> {
        if let Some((with, found)) = &*doc.found.borrow()
            && with == cfg
        {
            return found.clone();
        }
        let found = lint::run(&doc.path, &doc.path, &doc.text, cfg, &self.projects);
        let found = Rc::new(found);
        *doc.found.borrow_mut() = Some((cfg.clone(), found.clone()));
        found
    }

    fn publish(&self, uri: &str) {
        let Some(doc) = self.docs.get(uri) else {
            return;
        };
        // the files around it may have changed
        doc.found.take();
        let lines = Lines::new(&doc.text, self.utf8);
        let diag = |start, end, severity, code: &str, message: &str| {
            format!(
                "{{\"range\":{},\"severity\":{severity},\"code\":{},\"source\":\"groovyfmt\",\"message\":{}}}",
                lines.range(start, end),
                js(code),
                js(message)
            )
        };
        let setup = self.setup(doc);
        if let Setup::Cfg(cfg) = &setup {
            self.tell(cfg);
        }
        let ds: Vec<String> = match setup {
            Setup::Off => Vec::new(),
            Setup::Broken(e) => vec![diag(0, 0, 1, "config", &e)],
            Setup::Cfg(cfg) => match (&*self.found(doc, &cfg), self.baseline_of(doc, &cfg)) {
                (_, Err(e)) => vec![diag(0, 0, 1, "baseline", &e)],
                (Ok(vs), Ok(base)) => {
                    // what the config's baseline holds is not reported, as on the command line
                    let vs = match &base {
                        Some((b, rel)) => &b.filter(rel, &doc.text, vs.clone()).0,
                        None => vs,
                    };
                    vs.iter()
                        .map(|v| {
                            let (s, e) = (
                                lines.offset(v.line, v.col),
                                lines.offset(v.end_line, v.end_col),
                            );
                            diag(s, e, severity(&cfg, v), v.rule, &v.message)
                        })
                        .collect()
                }
                (Err(why), _) => {
                    let errors = syntax::check(&doc.path, &doc.text).0;
                    if errors.is_empty() {
                        // it parses: nested too deep, say
                        vec![diag(0, 0, 2, "lint", why)]
                    } else {
                        errors
                            .iter()
                            .map(|e| {
                                let (s, end) = (
                                    lines.offset(e.line, e.col),
                                    lines.offset(e.end_line, e.end_col),
                                );
                                diag(s, end, 1, crate::report::PARSE_RULE, &e.message)
                            })
                            .collect()
                    }
                }
            },
        };
        self.notify_diagnostics(uri, doc.version.as_deref(), &ds.join(","));
    }

    /// What a run on the command line says of `cfg` on stderr: a message to show when the
    /// configuration isn't read at all, else one for the log.
    fn tell(&self, cfg: &Config) {
        let Some(n) = &cfg.notice else {
            return;
        };
        if self.told.borrow_mut().insert(n.clone()) {
            let (method, kind) = match cfg.file {
                None => ("showMessage", 2),
                Some(_) => ("logMessage", 3),
            };
            send(&format!(
                "{{\"jsonrpc\":\"2.0\",\"method\":\"window/{method}\",\"params\":{{\"type\":{kind},\"message\":{}}}}}",
                js(&format!("groovyfmt: {n}"))
            ));
        }
    }

    fn notify_diagnostics(&self, uri: &str, version: Option<&str>, diagnostics: &str) {
        let version = version.map_or(String::new(), |v| format!(",\"version\":{v}"));
        send(&format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{{\"uri\":{}{version},\"diagnostics\":[{diagnostics}]}}}}",
            js(uri)
        ));
    }

    /// The open document a request names, with its config; `None` if there is nothing to do.
    fn doc(&self, params: &Value) -> Option<(&Doc, Arc<Config>)> {
        let doc = self
            .docs
            .get(params.get("textDocument").get("uri").str()?)?;
        match self.setup(doc) {
            Setup::Cfg(c) => Some((doc, c)),
            _ => None,
        }
    }

    fn formatting(&self, params: &Value, range: bool) -> Reply {
        let Some((doc, cfg)) = self.doc(params) else {
            return Ok("[]".into());
        };
        let lines = Lines::new(&doc.text, self.utf8);
        let out = if range {
            let r = params.get("range");
            let (Some(s), Some(e)) = (
                lines.offset_of(r.get("start")),
                lines.offset_of(r.get("end")),
            ) else {
                return Err((INVALID_PARAMS, "bad range".into()));
            };
            let first = lines.line_of(s);
            // a selection ending at the start of a line doesn't take that line
            let at_line_start = e > s && lines.rows().binary_search(&e).is_ok();
            let last = (lines.line_of(e) - usize::from(at_line_start)).max(first);
            crate::format::format_lines(&doc.text, &cfg.style.of(&doc.path), &[(first, last)])
        } else {
            format(&doc.text, &cfg.style.of(&doc.path))
        };
        Ok(match out {
            // format checked the tokens; this re-checks the one promise an edit must keep:
            // only whitespace changes (normalize_spacing may add some between tokens)
            Outcome::Formatted(new) if non_whitespace(&doc.text).eq(non_whitespace(&new)) => {
                edits(&lines, &new)
            }
            _ => "[]".into(),
        })
    }

    fn code_actions(&self, params: &Value) -> Reply {
        let Some((doc, cfg)) = self.doc(params) else {
            return Ok("[]".into());
        };
        let only: Vec<&str> = params
            .get("context")
            .get("only")
            .arr()
            .iter()
            .filter_map(Value::str)
            .collect();
        let want = |kind: &str| {
            only.is_empty()
                || only
                    .iter()
                    .any(|o| kind == *o || kind.strip_prefix(o).is_some_and(|r| r.starts_with('.')))
        };
        let (Ok(vs), Ok(base)) = (&*self.found(doc, &cfg), self.baseline_of(doc, &cfg)) else {
            return Ok("[]".into());
        };
        // nothing the baseline holds is fixed, as on the command line
        let held = |v: &lint::Violation| {
            base.as_ref()
                .is_some_and(|(b, rel)| b.covers_line(rel, v.rule, &doc.text, v.line))
        };
        let fixable: Vec<_> = vs.iter().filter(|v| v.fix.is_some() && !held(v)).collect();
        let lines = Lines::new(&doc.text, self.utf8);
        let uri = js(params.get("textDocument").get("uri").str().unwrap_or(""));
        let version = doc.version.as_deref().unwrap_or("null");
        // the edit, or for a client that asks for it later, what `resolve` finds it by; a fix
        // that turns out to be refused is then offered, and picking it says why
        let action =
            |title: &str, kind: &str, extra: &str, which: &str, fix: &dyn Fn() -> Fixed| {
                let edit = if self.resolves {
                    format!("\"data\":{{\"uri\":{uri},\"version\":{version}{which}}}")
                } else {
                    format!("\"edit\":{}", workspace_edit(&uri, &lines, &fix().ok()?))
                };
                Some(format!(
                    "{{\"title\":{},\"kind\":{}{extra},{edit}}}",
                    js(title),
                    js(kind)
                ))
            };
        let mut out = Vec::new();
        // the fixes of one answer share the work that patterns may take
        let _fixing = lint::fixing();
        if want("quickfix") {
            let r = params.get("range");
            let (Some(rs), Some(re)) = (
                lines.offset_of(r.get("start")),
                lines.offset_of(r.get("end")),
            ) else {
                return Err((INVALID_PARAMS, "bad range".into()));
            };
            for v in fixable
                .iter()
                .filter(|v| {
                    let (s, e) = (
                        lines.offset(v.line, v.col),
                        lines.offset(v.end_line, v.end_col),
                    );
                    s <= re && rs <= e
                })
                .take(MAX_QUICK_FIXES)
            {
                let (s, e) = (
                    lines.offset(v.line, v.col),
                    lines.offset(v.end_line, v.end_col),
                );
                let diag = format!(
                    ",\"diagnostics\":[{{\"range\":{},\"severity\":{},\"code\":{},\"source\":\"groovyfmt\",\"message\":{}}}],\"isPreferred\":true",
                    lines.range(s, e),
                    severity(&cfg, v),
                    js(v.rule),
                    js(&v.message)
                );
                let which = format!(
                    ",\"rule\":{},\"line\":{},\"col\":{},\"message\":{}",
                    js(v.rule),
                    v.line,
                    v.col,
                    js(&v.message)
                );
                out.extend(action(
                    &format!("Fix {}: {}", v.rule, v.message),
                    "quickfix",
                    &diag,
                    &which,
                    &|| self.fix_one(doc, &cfg, (v.rule, v.line, v.col, &v.message)),
                ));
            }
        }
        if want(FIX_ALL) && fixable.iter().any(|v| v.rule != NOT_ON_SAVE) {
            out.extend(action(
                "Fix all auto-fixable problems",
                FIX_ALL,
                "",
                "",
                &|| self.fix_all(doc, &cfg, base.as_ref()),
            ));
        }
        Ok(format!("[{}]", out.join(",")))
    }

    /// The document with the violation at (rule, line, column) with this message fixed.
    fn fix_one(&self, doc: &Doc, cfg: &Config, which: (&str, usize, usize, &str)) -> Fixed {
        // ponytail: "this violation" is matched by rule, place and message, so if fixing it
        // exposes an identical one where it was (a third copy of an import), that one goes
        // too; fix's checks still apply to the result
        self.fix(doc, cfg, |v, _| {
            (v.rule, v.line, v.col, v.message.as_str()) == which
        })
    }

    /// The document with everything fixed that the config enables and the baseline doesn't hold,
    /// but not `NOT_ON_SAVE`.
    fn fix_all(&self, doc: &Doc, cfg: &Config, base: Option<&(Arc<Baseline>, String)>) -> Fixed {
        self.fix(doc, cfg, |v, text| {
            v.rule != NOT_ON_SAVE
                && cfg.rule_enabled(v.rule)
                && !base.is_some_and(|(b, rel)| b.covers_line(rel, v.rule, text, v.line))
        })
    }

    fn fix(
        &self,
        doc: &Doc,
        cfg: &Config,
        wanted: impl Fn(&lint::Violation, &str) -> bool,
    ) -> Fixed {
        let compile = cfg.gradle_compile_replacement.as_deref();
        match fix::fix(
            &doc.path,
            &doc.text,
            compile,
            &self.projects.gradle_context().for_config(cfg),
            wanted,
        ) {
            Fix::Fixed(new, _) => Ok(new),
            Fix::Refused(why) => Err(why),
            Fix::Nothing => Err("there is nothing left to fix"),
        }
    }

    /// `codeAction/resolve`: the action again, with its edit; an error if the fix is refused.
    fn resolve(&self, action: &Value) -> Reply {
        let data = action.get("data");
        let Value::Obj(members) = action else {
            return Err((INVALID_PARAMS, "not a code action".into()));
        };
        let Some(uri) = data.get("uri").str() else {
            return Err((INVALID_PARAMS, "not an action of this server".into()));
        };
        let changed = || (CONTENT_MODIFIED, "the document has changed".to_string());
        let doc = self.docs.get(uri).ok_or_else(changed)?;
        let version = match data.get("version") {
            Value::Num(n) => Some(n.as_str()),
            _ => None,
        };
        if version != doc.version.as_deref() {
            return Err(changed());
        }
        let Setup::Cfg(cfg) = self.setup(doc) else {
            return Err(changed());
        };
        let num = |k: &str| data.get(k).u32().map(|n| n as usize);
        let new = if data.get("rule").is_null() {
            let base = self
                .baseline_of(doc, &cfg)
                .map_err(|e| (REQUEST_FAILED, e))?;
            self.fix_all(doc, &cfg, base.as_ref())
        } else {
            let (Some(rule), Some(line), Some(col), Some(message)) = (
                data.get("rule").str(),
                num("line"),
                num("col"),
                data.get("message").str(),
            ) else {
                return Err((INVALID_PARAMS, "not an action of this server".into()));
            };
            self.fix_one(doc, &cfg, (rule, line, col, message))
        }
        .map_err(|why| (REQUEST_FAILED, format!("not fixed: {why}")))?;
        let mut parts: Vec<String> = members
            .iter()
            .filter(|(k, _)| k != "edit")
            .map(|(k, v)| format!("{}:{}", js(k), json::write(v)))
            .collect();
        let lines = Lines::new(&doc.text, self.utf8);
        parts.push(format!(
            "\"edit\":{}",
            workspace_edit(&js(uri), &lines, &new)
        ));
        Ok(format!("{{{}}}", parts.join(",")))
    }

    /// The step, or the method of one, that a request's position is on, with the document and
    /// the files that define it (at least one).
    fn step_at(&self, params: &Value) -> Result<Option<Step<'_>>, (i32, String)> {
        let uri = params.get("textDocument").get("uri").str().unwrap_or("");
        let doc = match self.docs.get(uri) {
            Some(d) if d.text.len() as u64 <= MAX_FILE_BYTES => d,
            _ => return Ok(None),
        };
        let Some(at) = Lines::new(&doc.text, self.utf8).offset_of(params.get("position")) else {
            return Err((INVALID_PARAMS, "bad position".into()));
        };
        let open = self.open_paths();
        let files = |step: &str| {
            let found = self.projects.step_files(&doc.path, step, &open);
            found.unwrap_or_else(|e| {
                log(&e);
                Vec::new()
            })
        };
        let is_step = |name: &str| !files(name).is_empty();
        let Some(target) = nav::target(&doc.path, &doc.text, at, is_step) else {
            return Ok(None);
        };
        let files = files(&target.step);
        Ok((!files.is_empty()).then_some(Step { doc, target, files }))
    }

    fn open_paths(&self) -> Vec<&Path> {
        self.docs.values().map(|d| d.path.as_path()).collect()
    }

    /// Where `step` is defined, as JSON Locations.
    fn declared(&self, step: &Step) -> Vec<String> {
        let method = step.target.method.as_deref();
        let mut out = Vec::new();
        for f in &step.files {
            let (uri, text) = self.text_of(f);
            let mut spans = nav::methods(&text, method.unwrap_or("call"));
            if spans.is_empty() && method.is_none() {
                spans.push(0..0);
            }
            out.extend(locations(&uri, &text, &spans, self.utf8));
        }
        out
    }

    /// `textDocument/definition`: where the shared library step, or the method of one, under the
    /// cursor is defined, as a list of Locations; `null` when it isn't one.
    fn definition(&self, params: &Value) -> Reply {
        let found = self
            .step_at(params)?
            .map_or(Vec::new(), |s| self.declared(&s));
        Ok(if found.is_empty() {
            "null".into()
        } else {
            format!("[{}]", found.join(","))
        })
    }

    /// `textDocument/hover`: the signatures of the shared library step, or the method of one,
    /// under the cursor, and for a step the help that Jenkins shows, `vars/<step>.txt`. As plain
    /// text, since the help may hold HTML. `null` when there is neither.
    fn hover(&self, params: &Value) -> Reply {
        let Some(step) = self.step_at(params)? else {
            return Ok("null".into());
        };
        let method = step.target.method.as_deref();
        let mut parts = Vec::new();
        for f in &step.files {
            let signatures = nav::signatures(&self.text_of(f).1, method.unwrap_or("call"));
            if !signatures.is_empty() {
                parts.push(signatures.join("\n"));
            }
            if method.is_none() {
                parts.extend(help(&step.doc.path, &f.with_extension("txt")));
            }
        }
        Ok(if parts.is_empty() {
            "null".into()
        } else {
            format!(
                "{{\"contents\":{{\"kind\":\"plaintext\",\"value\":{}}}}}",
                js(&parts.join("\n\n"))
            )
        })
    }

    /// `textDocument/references`: the uses in the project of the step, or the method of one,
    /// under the cursor, as a list of Locations; `null` when it isn't one. An error, and not
    /// some of them, if there are too many files to look in.
    fn references(&self, params: &Value) -> Reply {
        let Some(step) = self.step_at(params)? else {
            return Ok("null".into());
        };
        let failed = |e: String| {
            log(&e);
            (REQUEST_FAILED, e)
        };
        let open_paths = self.open_paths();
        let mut files = self
            .projects
            .files(&step.doc.path, &open_paths)
            .map_err(failed)?;
        // a step file that the config excludes is still the step's
        files.extend(step.files.iter().cloned());
        files.retain(|f| nav::may_call(f));
        files.sort();
        files.dedup();
        let open: HashMap<&Path, (&str, &str)> = self
            .docs
            .iter()
            .map(|(uri, d)| (d.path.as_path(), (uri.as_str(), d.text.as_str())))
            .collect();
        let (projects, utf8, target) = (&self.projects, self.utf8, &step.target);
        // a call of it by name alone may then be of that step (`nav::target`)
        let method = target.method.as_deref().unwrap_or("call");
        let ambiguous = !projects
            .step_files(&step.doc.path, method, &open_paths)
            .map_err(failed)?
            .is_empty();
        let (parsed, unparsed) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let found = par_map(&files, |f| {
            let (uri, text) = match open.get(f) {
                Some((uri, text)) => (uri.to_string(), Cow::Borrowed(*text)),
                None => (path_uri(f), Cow::Owned(read_text(f))),
            };
            let own = step.files.iter().any(|s| s == f);
            if text.len() as u64 > MAX_FILE_BYTES
                || !(own || nav::mentions(&text, &target.step))
                || parsed.fetch_add(1, Relaxed) >= MAX_FILES_PARSED
            {
                return Ok(Vec::new());
            }
            let Some(spans) = nav::references(&text, target, own && !ambiguous) else {
                unparsed.fetch_add(1, Relaxed);
                return Ok(Vec::new());
            };
            // the same name may be another library's step there
            if spans.is_empty()
                || !own
                    && !projects
                        .step_files(f, &target.step, &open_paths)?
                        .iter()
                        .any(|s| step.files.contains(s))
            {
                return Ok(Vec::new());
            }
            Ok(locations(&uri, &text, &spans, utf8))
        });
        if parsed.into_inner() > MAX_FILES_PARSED {
            return Err(failed(format!(
                "over {MAX_FILES_PARSED} files mention {}: too many to search",
                target.step
            )));
        }
        let unparsed = unparsed.into_inner();
        if unparsed > 0 {
            log(&format!(
                "looked for no uses of {} in {unparsed} files that don't parse",
                target.step
            ));
        }
        let mut out = Vec::new();
        if params.get("context").get("includeDeclaration") == &Value::Bool(true) {
            out = self.declared(&step);
        }
        for f in found {
            out.extend(f.map_err(failed)?);
        }
        Ok(format!("[{}]", out.join(",")))
    }

    /// The URI and text of a project's file, the client's if it has the file open; no text for
    /// one that can't be read.
    fn text_of(&self, path: &Path) -> (String, Cow<'_, str>) {
        if let Some((uri, doc)) = self.docs.iter().find(|(_, d)| d.path == path) {
            return (uri.clone(), Cow::Borrowed(&doc.text));
        }
        (path_uri(path), Cow::Owned(read_text(path)))
    }

    /// `quiet`: a newer change of the document is waiting, whose diagnostics replace this
    /// one's, so they aren't worked out.
    fn open(&mut self, uri: &str, text: String, version: &Value, quiet: bool) {
        let Some(path) = uri_path(uri) else {
            return;
        };
        let version = match version {
            Value::Num(n) => Some(n.clone()),
            _ => None,
        };
        self.docs.insert(
            uri.to_string(),
            Doc {
                path,
                text,
                version,
                found: RefCell::default(),
            },
        );
        if !quiet {
            self.publish(uri);
        }
    }

    fn initialize(&mut self, params: &Value) -> Reply {
        self.utf8 = params
            .get("capabilities")
            .get("general")
            .get("positionEncodings")
            .arr()
            .iter()
            .any(|e| e.str() == Some("utf-8"));
        let actions = params
            .get("capabilities")
            .get("textDocument")
            .get("codeAction");
        let resolvable = actions.get("resolveSupport").get("properties").arr();
        // `data` is what an action is found again by
        self.resolves = resolvable.iter().any(|p| p.str() == Some("edit"))
            && actions.get("dataSupport") == &Value::Bool(true);
        self.initialized = true;
        let resolve = if self.resolves {
            ",\"resolveProvider\":true"
        } else {
            ""
        };
        Ok(format!(
            "{{\"capabilities\":{{\"positionEncoding\":\"{}\",\"textDocumentSync\":{{\"openClose\":true,\"change\":1,\"save\":true}},\"documentFormattingProvider\":true,\"documentRangeFormattingProvider\":true,\"definitionProvider\":true,\"referencesProvider\":true,\"hoverProvider\":true,\"codeActionProvider\":{{\"codeActionKinds\":[\"quickfix\",\"{FIX_ALL}\"]{resolve}}}}},\"serverInfo\":{{\"name\":\"groovyfmt\",\"version\":\"{}\"}}}}",
            if self.utf8 { "utf-8" } else { "utf-16" },
            env!("CARGO_PKG_VERSION")
        ))
    }

    fn request(&mut self, method: &str, params: &Value) -> Reply {
        if self.shutdown {
            return Err((INVALID_REQUEST, "the server is shut down".into()));
        }
        if method == "initialize" {
            return if self.initialized {
                Err((INVALID_REQUEST, "already initialized".into()))
            } else {
                self.initialize(params)
            };
        }
        if !self.initialized {
            return Err((SERVER_NOT_INITIALIZED, "not initialized".into()));
        }
        match method {
            "shutdown" => {
                self.shutdown = true;
                Ok("null".into())
            }
            "textDocument/formatting" => self.formatting(params, false),
            "textDocument/rangeFormatting" => self.formatting(params, true),
            "textDocument/definition" => self.definition(params),
            "textDocument/hover" => self.hover(params),
            "textDocument/references" => self.references(params),
            "textDocument/codeAction" => self.code_actions(params),
            "codeAction/resolve" => self.resolve(params),
            // for the test of what a panic does, in builds with debug assertions only
            #[cfg(debug_assertions)]
            "groovyfmt/panic" => panic!("asked to"),
            _ => Err((METHOD_NOT_FOUND, format!("unknown method {method}"))),
        }
    }

    /// `replaced`: a later change of the same document is already waiting.
    fn notification(&mut self, method: &str, params: &Value, replaced: bool) {
        if !self.initialized || self.shutdown {
            return;
        }
        let uri = params
            .get("textDocument")
            .get("uri")
            .str()
            .unwrap_or("")
            .to_string();
        match method {
            "textDocument/didOpen" => {
                let td = params.get("textDocument");
                if let Some(text) = td.get("text").str() {
                    self.open(&uri, text.to_string(), td.get("version"), false);
                }
            }
            "textDocument/didChange" => {
                // full sync: the last change is the whole text, which also brings back a
                // document `forget_all` dropped; a ranged change (which this server never
                // asked for) can't be applied, so the document is dropped
                match params.get("contentChanges").arr().last() {
                    Some(c) if c.get("range").is_null() && c.get("text").str().is_some() => {
                        let text = c.get("text").str().unwrap_or("").to_string();
                        let version = params.get("textDocument").get("version");
                        self.open(&uri, text, version, replaced);
                    }
                    _ => {
                        self.docs.remove(&uri);
                        self.notify_diagnostics(&uri, None, "");
                    }
                }
            }
            "textDocument/didClose" => {
                if self.docs.remove(&uri).is_some() {
                    self.notify_diagnostics(&uri, None, "");
                }
            }
            // a file on disk changed: what the other files use may have too
            "textDocument/didSave" => {
                self.projects.clear();
                self.baselines.borrow_mut().clear();
                self.publish(&uri);
            }
            // a config may have changed: diagnostics again for every open document
            "workspace/didChangeConfiguration" | "workspace/didChangeWatchedFiles" => {
                self.projects.clear();
                self.baselines.borrow_mut().clear();
                let uris: Vec<String> = self.docs.keys().cloned().collect();
                for u in uris {
                    self.publish(&u);
                }
            }
            _ => {}
        }
    }

    /// A message we could not read may have been a change to a document, so every document
    /// is forgotten (and its diagnostics cleared) until the client sends it again; no edit is
    /// ever computed against text the client no longer has.
    fn forget_all(&mut self) {
        for (uri, _) in std::mem::take(&mut self.docs) {
            self.notify_diagnostics(&uri, None, "");
        }
    }
}

fn respond(id: &str, reply: Reply) {
    send(&match reply {
        Ok(result) => format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}"),
        Err((code, message)) => format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":{code},\"message\":{}}}}}",
            js(&message)
        ),
    });
}

/// A message, or what came instead of one.
enum Incoming {
    Message(Value),
    /// A body that isn't JSON, and why.
    Unreadable(String),
    TooLarge,
    /// The end of input, or the broken framing after which nothing more can be read.
    End(Option<String>),
}

/// Messages read ahead, on a thread of their own, so a change can be seen to be out of date:
/// this many in the channel and as many in `run`'s queue. A client that sends more waits, as
/// on a pipe. Few, since each may hold a whole document.
const READ_AHEAD: usize = 16;

/// Read messages from stdin until the end of input.
fn read_ahead() -> Receiver<Incoming> {
    let (tx, rx) = sync_channel(READ_AHEAD);
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        loop {
            let next = match read_frame(&mut input) {
                Ok(Some(Frame::Body(body))) => match std::str::from_utf8(&body)
                    .map_err(|e| e.to_string())
                    .and_then(json::parse)
                {
                    Ok(m) => Incoming::Message(m),
                    Err(e) => Incoming::Unreadable(e),
                },
                Ok(Some(Frame::TooLarge)) => Incoming::TooLarge,
                Ok(None) => Incoming::End(None),
                Err(e) => Incoming::End(Some(e)),
            };
            let end = matches!(next, Incoming::End(_));
            if tx.send(next).is_err() || end {
                return;
            }
        }
    });
    rx
}

/// Whether a later change of the document that `params` (of a change) names is in `waiting`,
/// before the session ends.
fn replaced(waiting: &VecDeque<Incoming>, params: &Value) -> bool {
    let uri = |p: &Value| p.get("textDocument").get("uri").str().map(str::to_string);
    let messages = waiting.iter().filter_map(|m| match m {
        Incoming::Message(m) => Some(m),
        _ => None,
    });
    messages
        .take_while(|m| !matches!(m.get("method").str(), Some("shutdown" | "exit")))
        // with an id it is a request, which is refused
        .any(|m| {
            m.get("method").str() == Some("textDocument/didChange")
                && m.get("id").is_null()
                && uri(m.get("params")) == uri(params)
        })
}

/// Serve until `exit` or the end of input: exit status 0 after `shutdown`, else 1.
pub fn run(fixed: Option<Config>, indent: Option<usize>) -> i32 {
    let mut s = Server::new(fixed, indent);
    let input = read_ahead();
    let mut waiting: VecDeque<Incoming> = VecDeque::new();
    loop {
        // the reader ends its thread only after an `End`
        let next = waiting
            .pop_front()
            .or_else(|| input.recv().ok())
            .unwrap_or(Incoming::End(None));
        let msg = match next {
            Incoming::Message(m) => m,
            Incoming::TooLarge => {
                log(&format!("skipped a message over {MAX_MESSAGE} bytes"));
                s.forget_all();
                continue;
            }
            Incoming::End(None) => return i32::from(!s.shutdown),
            Incoming::End(Some(e)) => {
                log(&e);
                return 1;
            }
            Incoming::Unreadable(e) => {
                log(&format!("unreadable message: {e}"));
                s.forget_all();
                respond("null", Err((PARSE_ERROR, e)));
                continue;
            }
        };
        let id = match msg.get("id") {
            Value::Num(n) => Some(n.clone()),
            Value::Str(t) => Some(js(t)),
            Value::Null => None,
            _ => {
                respond("null", Err((INVALID_REQUEST, "bad id".into())));
                continue;
            }
        };
        let Some(method) = msg.get("method").str() else {
            // a response to a request we never send, or not a message at all
            if msg.get("result").is_null() && msg.get("error").is_null() {
                respond(
                    id.as_deref().unwrap_or("null"),
                    Err((INVALID_REQUEST, "no method".into())),
                );
            }
            continue;
        };
        if method == "exit" {
            return i32::from(!s.shutdown);
        }
        let params = msg.get("params");
        while waiting.len() < READ_AHEAD
            && let Ok(later) = input.try_recv()
        {
            waiting.push_back(later);
        }
        let replaced = matches!(method, "textDocument/didChange" | "textDocument/codeAction")
            && replaced(&waiting, params);
        // a bug in formatting or linting one document fails that request, not the server
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &id {
            // the actions would be for a text that is no longer there, and take another lint
            Some(_) if replaced => Some(Err((
                CONTENT_MODIFIED,
                "the document has changed".to_string(),
            ))),
            Some(_) => Some(s.request(method, params)),
            None => {
                s.notification(method, params, replaced);
                None
            }
        }));
        match (id, result) {
            (Some(id), Ok(Some(reply))) => respond(&id, reply),
            (Some(id), Err(_)) => respond(
                &id,
                Err((INTERNAL_ERROR, "internal error, please report".into())),
            ),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(input: &[u8]) -> Vec<Result<Option<Frame>, String>> {
        // one byte per read, as a slow pipe delivers it
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(buf.len()).min(1);
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let mut r = std::io::BufReader::with_capacity(3, Slow(input));
        let mut out = Vec::new();
        loop {
            let f = read_frame(&mut r);
            let stop = !matches!(f, Ok(Some(_)));
            out.push(f);
            if stop {
                return out;
            }
        }
    }

    fn body(s: &str) -> Result<Option<Frame>, String> {
        Ok(Some(Frame::Body(s.as_bytes().to_vec())))
    }

    /// Each lint can take the seconds that patterns may, so a change of a document is linted
    /// once, for the diagnostics and the actions alike, and all fixes of an answer share one
    /// budget.
    #[test]
    fn a_change_is_linted_once() {
        let done = lint::work_done;
        let cfg = "[lint]\nIllegalRegex = { regex = '(a|=|1|\\s)*b|a' }\nUnnecessarySemicolon = { applyToFileNames = '*.groovy' }\n";
        let mut s = Server::new(Some(Config::parse(cfg).unwrap()), None);
        let uri = "file:///nowhere/A.groovy";
        let before = done();
        s.open(uri, "a = 1;\n".repeat(200), &Value::Null, false);
        let once = done() - before;
        assert!(once > 100_000, "{once}");
        let ask = r#"{"textDocument":{"uri":"file:///nowhere/A.groovy"},"range":{"start":{"line":0,"character":0},"end":{"line":50,"character":0}},"context":{}}"#;
        let ask = json::parse(ask).unwrap();
        let actions = s.code_actions(&ask).unwrap();
        assert_eq!(
            actions.matches("\"kind\":\"quickfix\"").count(),
            MAX_QUICK_FIXES
        );
        let more = done() - before - once;
        assert!(more < once / 100, "{once} {more}");
        // a new text is linted, and so is the same one when files around it may have changed
        s.open(uri, "a = 1;\n".repeat(100), &Value::Null, false);
        s.code_actions(&ask).unwrap();
        let before = done();
        s.publish(uri);
        assert!(done() - before > once / 10);
    }

    #[test]
    fn only_a_later_change_of_the_document_replaces_one() {
        let msg = |m: &str| Incoming::Message(json::parse(m).unwrap());
        let change = |uri: &str, id: &str| {
            msg(&format!(
                r#"{{{id}"method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
            ))
        };
        let params = json::parse(r#"{"textDocument":{"uri":"a"}}"#).unwrap();
        let waiting = |ms: Vec<Incoming>| replaced(&ms.into(), &params);
        assert!(!waiting(vec![]));
        assert!(waiting(vec![
            Incoming::TooLarge,
            change("b", ""),
            change("a", "")
        ]));
        assert!(!waiting(vec![change("b", "")]));
        // a request, which stores nothing, and a change after the session's end
        assert!(!waiting(vec![change("a", r#""id":5,"#)]));
        let end = || msg(r#"{"id":9,"method":"shutdown"}"#);
        assert!(!waiting(vec![end(), change("a", "")]));
        assert!(waiting(vec![change("a", ""), end()]));
    }

    #[test]
    fn framing() {
        // two messages in one read, split across reads, other headers, any header case
        let input = b"Content-Length: 2\r\n\r\n{}content-length:3\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n[1]";
        assert_eq!(frames(input), [body("{}"), body("[1]"), Ok(None)]);
        // the length counts bytes, not characters
        let input = "Content-Length: 4\r\n\r\n\"é\"".as_bytes();
        assert_eq!(frames(input), [body("\"é\""), Ok(None)]);
        assert_eq!(frames(b""), [Ok(None)]);
    }

    #[test]
    fn broken_framing_is_an_error() {
        for input in [
            &b"Content-Type: x\r\n\r\n{}"[..],
            b"Content-Length: x\r\n\r\n{}",
            b"Content-Length: -1\r\n\r\n{}",
            b"Content-Length: 99999999999999999999999\r\n\r\n",
            b"garbage\r\n\r\n",
            b"\r\n",
            b"Content-Length: 5\r\n\r\n{}",
            b"Content-Length: 5\r\n",
        ] {
            let got = frames(input);
            assert!(
                got.last().unwrap().is_err(),
                "{:?}: {got:?}",
                String::from_utf8_lossy(input)
            );
        }
        // no line break for megabytes: refused after one header line's worth
        assert!(frames(&vec![b'a'; 1 << 20])[0].is_err());
        let many: Vec<u8> = b"X: y\r\n".repeat(100);
        assert!(frames(&many)[0].is_err());
    }

    #[test]
    fn huge_messages_are_skipped_not_buffered() {
        let mut input = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE + 1).into_bytes();
        input.resize(input.len() + MAX_MESSAGE + 1, b'x');
        input.extend(b"Content-Length: 2\r\n\r\n{}");
        let mut r = std::io::BufReader::new(&input[..]);
        assert_eq!(read_frame(&mut r), Ok(Some(Frame::TooLarge)));
        assert_eq!(read_frame(&mut r), body("{}"));
        // a huge length with the input ending early
        let mut r = std::io::BufReader::new(&b"Content-Length: 999999999999\r\n\r\nabc"[..]);
        assert!(read_frame(&mut r).is_err());
    }

    #[test]
    fn file_uris() {
        let p = |u: &str| uri_path(u).map(|p| p.to_string_lossy().into_owned());
        #[cfg(unix)]
        {
            assert_eq!(
                p("file:///home/a/B.groovy").as_deref(),
                Some("/home/a/B.groovy")
            );
            assert_eq!(
                p("file:///a%20b/%C3%A9%23x.gradle").as_deref(),
                Some("/a b/é#x.gradle")
            );
            assert_eq!(
                p("FILE://localhost/x/Jenkinsfile").as_deref(),
                Some("/x/Jenkinsfile")
            );
            assert_eq!(p("file:///x/A.groovy#frag").as_deref(), Some("/x/A.groovy"));
            assert_eq!(p("file:///c%3A/x").as_deref(), Some("/c:/x"));
            // bytes that aren't UTF-8 are a valid file name on unix
            assert_eq!(uri_path("file:///x%FF").unwrap().as_os_str().len(), 3);
        }
        #[cfg(windows)]
        {
            // as VS Code sends them: a lowercase drive and an escaped colon
            assert_eq!(
                p("file:///c%3A/Users/a/B.groovy").as_deref(),
                Some("c:/Users/a/B.groovy")
            );
            assert_eq!(
                p("file:///C:/a%20b/%C3%A9%23x.gradle").as_deref(),
                Some("C:/a b/é#x.gradle")
            );
            let file = uri_path("file:///C:/x/Jenkinsfile").unwrap();
            assert_eq!(file.file_name().unwrap(), "Jenkinsfile");
            assert!(file.is_absolute(), "{file:?}");
            // a name is UTF-16 there: bytes that aren't UTF-8 name nothing
            assert_eq!(uri_path("file:///C:/x%FF"), None);
        }
        for bad in [
            "untitled:Untitled-1",
            "https://example.com/A.groovy",
            "file://server/share/A.groovy",
            "file:A.groovy",
            "file://",
            "file:///a%2",
            "file:///a%zz",
            "file:///a%+1",
            "file:///a%00b",
            "file",
            "",
        ] {
            assert_eq!(uri_path(bad), None, "{bad}");
        }
    }

    fn lsp_pos(l: &Lines, off: usize) -> (u32, u32) {
        let v = json::parse(&l.pos(off)).unwrap();
        (
            v.get("line").u32().unwrap(),
            v.get("character").u32().unwrap(),
        )
    }

    fn at(line: u32, ch: u32) -> Value {
        json::parse(&format!("{{\"line\":{line},\"character\":{ch}}}")).unwrap()
    }

    #[test]
    fn positions_in_utf16_and_utf8() {
        // tab, BMP and astral characters; a CRLF line and a lone CR line
        let text = "\tx = '😀é'\r\ny\rz😀\n";
        let (u16, u8) = (Lines::new(text, false), Lines::new(text, true));
        // groovyfmt's line 1 column 8 is the `é` (characters: tab x space = space ' 😀 é)
        let e = u16.offset(1, 8);
        assert_eq!(&text[e..e + 2], "é");
        assert_eq!(lsp_pos(&u16, e), (0, 8), "😀 is two UTF-16 units");
        assert_eq!(lsp_pos(&u8, e), (0, 10), "and four UTF-8 bytes");
        assert_eq!(u16.offset_of(&at(0, 8)), Some(e));
        assert_eq!(u8.offset_of(&at(0, 10)), Some(e));
        // the end of line 1 is before the `\r`, and past it is clamped there
        let eol = text.find('\r').unwrap();
        assert_eq!(
            u16.offset(1, 99),
            eol + 1,
            "groovyfmt lines end at \\n, the \\r is in it"
        );
        assert_eq!(
            lsp_pos(&u16, eol + 1),
            (0, 10),
            "inside \\r\\n is the end of the line"
        );
        assert_eq!(u16.offset_of(&at(0, 99)), Some(eol));
        // the lone `\r` starts a new LSP line, not a groovyfmt one
        let z = text.find('z').unwrap();
        assert_eq!(lsp_pos(&u16, z), (2, 0));
        assert_eq!(u16.line_of(z), 2);
        // in a classic Mac file, lone `\r`s are groovyfmt lines too (`format_lines`)
        let mac = Lines::new("a\rb\rc", false);
        assert_eq!(mac.line_of(2), 2);
        assert_eq!(mac.line_of(4), 3);
        // a BOM isn't a column of line 1
        let bom = Lines::new("\u{feff}ab\ncd", false);
        assert_eq!(bom.offset(1, 2), 4);
        assert_eq!(bom.offset(2, 2), 7);
        assert_eq!(u16.offset_of(&at(2, 3)), Some(text.len() - 1));
        assert_eq!(lsp_pos(&u16, text.len()), (3, 0));
        assert_eq!(u16.offset_of(&at(9, 0)), Some(text.len()));
        // a position inside a surrogate pair lands on a char boundary
        let off = u16.offset_of(&at(2, 2)).unwrap();
        assert!(text.is_char_boundary(off));
        assert_eq!(
            u16.offset_of(&json::parse("{\"line\":-1,\"character\":0}").unwrap()),
            None
        );
    }

    #[test]
    fn edits_replace_only_the_changed_lines() {
        let old = "a\r\n  b\nc\n😀d  \ne\n";
        let new = "a\r\nb\nc\n😀d\ne\n";
        let l = Lines::new(old, false);
        let v = json::parse(&edits(&l, new)).unwrap();
        let e = &v.arr()[0];
        let r = e.get("range");
        assert_eq!(
            (
                r.get("start").get("line").u32(),
                r.get("start").get("character").u32()
            ),
            (Some(1), Some(0))
        );
        assert_eq!(
            (
                r.get("end").get("line").u32(),
                r.get("end").get("character").u32()
            ),
            (Some(4), Some(0))
        );
        assert_eq!(e.get("newText").str(), Some("b\nc\n😀d\n"));
        // to and from empty, and a missing final newline
        for (old, new) in [("", "x\n"), ("x\n", ""), ("x", "x\n"), ("a\nb", "a\nb\n")] {
            let l = Lines::new(old, false);
            let v = json::parse(&edits(&l, new)).unwrap();
            let e = &v.arr()[0];
            let s = l.offset_of(e.get("range").get("start")).unwrap();
            let t = l.offset_of(e.get("range").get("end")).unwrap();
            let applied = format!(
                "{}{}{}",
                &old[..s],
                e.get("newText").str().unwrap(),
                &old[t..]
            );
            assert_eq!(applied, new, "{old:?} -> {new:?}");
        }
    }
}
