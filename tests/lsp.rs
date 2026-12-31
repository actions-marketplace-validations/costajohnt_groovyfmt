//! `groovyfmt --lsp` end to end: scripted sessions against the built binary, each answer
//! compared with what the CLI does for the same text, path and config.

use groovyfmt::json::{self, Value};
use groovyfmt::report::string as js;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// The groovyfmt binary: GROOVYFMT_TEST_BIN when set (test binaries copied to another
/// machine, such as a Windows one, where the build's path doesn't exist), else cargo's.
fn bin() -> String {
    std::env::var("GROOVYFMT_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_groovyfmt").into())
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("groovyfmt-lsp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        // a repository of its own, as in tests/cli.rs
        std::fs::create_dir_all(p.join(".git")).unwrap();
        // canonical, so the URIs we build match what the server resolves
        Dir(std::fs::canonicalize(&p).unwrap())
    }
    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn uri(p: &Path) -> String {
    let path = p.to_str().unwrap();
    // Windows: the canonical `\\?\C:\x` is `file:///C:/x`
    #[cfg(windows)]
    let path = &format!("/{}", path.trim_start_matches(r"\\?\").replace('\\', "/"));
    let mut s = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Value>,
    next_id: u32,
}

impl Server {
    fn start(dir: &Path) -> Server {
        let mut child = Command::new(bin())
            .arg("--lsp")
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            loop {
                let mut len = None;
                loop {
                    let mut line = String::new();
                    if out.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    let (k, v) = line.split_once(": ").expect("header");
                    assert_eq!(k, "Content-Length");
                    len = Some(v.parse::<usize>().unwrap());
                }
                let mut body = vec![0; len.expect("Content-Length")];
                out.read_exact(&mut body).unwrap();
                let text = String::from_utf8(body).unwrap();
                let v = json::parse(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
                assert_eq!(v.get("jsonrpc").str(), Some("2.0"), "{text}");
                if tx.send(v).is_err() {
                    return;
                }
            }
        });
        Server {
            stdin: child.stdin.take(),
            child,
            rx,
            next_id: 0,
        }
    }

    fn raw(&mut self, bytes: &[u8]) {
        let _ = self.stdin.as_mut().unwrap().write_all(bytes);
        let _ = self.stdin.as_mut().unwrap().flush();
    }

    fn send(&mut self, body: &str) {
        self.raw(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
    }

    fn notify(&mut self, method: &str, params: &str) {
        self.send(&format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"{method}\",\"params\":{params}}}"
        ));
    }

    fn recv(&self) -> Value {
        self.rx
            .recv_timeout(Duration::from_secs(30))
            .expect("no message from the server within 30s")
    }

    /// A request's response; the next message must be it.
    fn request(&mut self, method: &str, params: &str) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"{method}\",\"params\":{params}}}"
        ));
        let v = self.recv();
        assert_eq!(v.get("id").u32(), Some(id), "{v:?}");
        v
    }

    fn result(&mut self, method: &str, params: &str) -> Value {
        let v = self.request(method, params);
        assert!(v.get("error").is_null(), "{method}: {v:?}");
        v.get("result").clone()
    }

    fn initialize(&mut self, encodings: &str) -> Value {
        let r = self.result(
            "initialize",
            &format!(
                "{{\"processId\":null,\"rootUri\":null,\"capabilities\":{{\"general\":{{\"positionEncodings\":{encodings}}}}}}}"
            ),
        );
        self.notify("initialized", "{}");
        r
    }

    fn diagnostics(&self, u: &str) -> Vec<Value> {
        let v = self.recv();
        assert_eq!(
            v.get("method").str(),
            Some("textDocument/publishDiagnostics"),
            "{v:?}"
        );
        assert_eq!(v.get("params").get("uri").str(), Some(u));
        v.get("params").get("diagnostics").arr().to_vec()
    }

    fn open(&mut self, u: &str, text: &str) -> Vec<Value> {
        self.notify(
            "textDocument/didOpen",
            &format!(
                "{{\"textDocument\":{{\"uri\":{},\"languageId\":\"groovy\",\"version\":1,\"text\":{}}}}}",
                js(u),
                js(text)
            ),
        );
        self.diagnostics(u)
    }

    /// Close stdin and wait (bounded) for the exit status.
    fn finish(mut self) -> (Option<i32>, String) {
        drop(self.stdin.take());
        for _ in 0..300 {
            if let Some(st) = self.child.try_wait().unwrap() {
                let mut err = String::new();
                self.child
                    .stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut err)
                    .unwrap();
                return (st.code(), err);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        panic!("server did not exit within 30s");
    }
}

fn cli(dir: &Path, args: &[&str], stdin: &str) -> (Option<i32>, String) {
    let mut c = Command::new(bin())
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    (o.status.code(), String::from_utf8(o.stdout).unwrap())
}

/// Offset of an LSP position in `text`, counting UTF-16 units or bytes.
fn offset(text: &str, p: &Value, utf8: bool) -> usize {
    let (line, ch) = (
        p.get("line").u32().unwrap() as usize,
        p.get("character").u32().unwrap() as usize,
    );
    let mut start = 0;
    for _ in 0..line {
        start += text[start..].find('\n').unwrap() + 1;
    }
    let mut u = 0;
    for (i, c) in text[start..].char_indices() {
        if u >= ch || c == '\n' {
            return start + i;
        }
        u += if utf8 { c.len_utf8() } else { c.len_utf16() };
    }
    text.len()
}

/// `edits` applied to `text`, last first.
fn apply(text: &str, edits: &[Value], utf8: bool) -> String {
    let mut es: Vec<(usize, usize, String)> = edits
        .iter()
        .map(|e| {
            let r = e.get("range");
            (
                offset(text, r.get("start"), utf8),
                offset(text, r.get("end"), utf8),
                e.get("newText").str().unwrap().to_string(),
            )
        })
        .collect();
    es.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut t = text.to_string();
    for (s, e, n) in es {
        t.replace_range(s..e, &n);
    }
    t
}

/// (code, severity, start line, start character, end line, end character)
fn summary(ds: &[Value]) -> Vec<(String, u32, u32, u32, u32, u32)> {
    ds.iter()
        .map(|d| {
            assert_eq!(d.get("source").str(), Some("groovyfmt"));
            assert!(d.get("message").str().is_some_and(|m| !m.is_empty()));
            let r = d.get("range");
            (
                d.get("code").str().unwrap().to_string(),
                d.get("severity").u32().unwrap(),
                r.get("start").get("line").u32().unwrap(),
                r.get("start").get("character").u32().unwrap(),
                r.get("end").get("line").u32().unwrap(),
                r.get("end").get("character").u32().unwrap(),
            )
        })
        .collect()
}

fn s(code: &str, sev: u32, l: u32, c: u32, el: u32, ec: u32) -> (String, u32, u32, u32, u32, u32) {
    (code.to_string(), sev, l, c, el, ec)
}

const MESSY: &str = "import java.util.List\nimport a.Unused\nclass A {\ndef f() {\nprintln '😀😀';   \ntry { g() } catch (Exception e) {}\n\n\n\nreturn 1;\n}\n}\n";

#[test]
fn a_full_session_matches_the_cli() {
    let d = Dir::new("session");
    d.write(
        ".groovyfmt.toml",
        "indent = 2\nexclude = [\"gen/**\"]\n\n[lint]\nEmptyCatchBlock = false\n",
    );
    let path = d.write("src/A.groovy", MESSY);
    let p = path.to_str().unwrap();
    let u = uri(&path);
    let mut srv = Server::start(&d.0);

    let init = srv.initialize("[\"utf-16\"]");
    let caps = init.get("capabilities");
    assert_eq!(caps.get("positionEncoding").str(), Some("utf-16"));
    assert_eq!(caps.get("textDocumentSync").get("change").u32(), Some(1));
    assert_eq!(
        caps.get("textDocumentSync").get("openClose"),
        &Value::Bool(true)
    );
    assert_eq!(caps.get("documentFormattingProvider"), &Value::Bool(true));
    assert_eq!(
        caps.get("documentRangeFormattingProvider"),
        &Value::Bool(true)
    );
    assert_eq!(
        caps.get("codeActionProvider").get("codeActionKinds").arr(),
        [
            Value::Str("quickfix".into()),
            Value::Str("source.fixAll.groovyfmt".into())
        ]
    );
    assert_eq!(init.get("serverInfo").get("name").str(), Some("groovyfmt"));

    // lint violations, as warnings; the `;` after two astral characters is at UTF-16
    // character 14, and the empty catch is off in the config
    let ds = srv.open(&u, MESSY);
    assert_eq!(
        summary(&ds),
        [
            s("UnusedImport", 2, 0, 0, 0, 21),
            // a rule added after the server: its name is the code too
            s("UnnecessaryGroovyImport", 2, 0, 0, 0, 21),
            s("UnusedImport", 2, 1, 0, 1, 15),
            s("UnnecessarySemicolon", 2, 4, 14, 4, 15),
            s("UnnecessarySemicolon", 2, 9, 8, 9, 9),
        ]
    );
    let (_, lint) = cli(&d.0, &["--lint", "--output-format", "json", p], "");
    assert_eq!(
        lint.matches("\"rule\":").count(),
        ds.len(),
        "the CLI reports the same: {lint}"
    );

    // formatting: one edit that gives byte for byte what --stdin does
    let edits = srv.result(
        "textDocument/formatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":8,\"insertSpaces\":false}}}}", js(&u)),
    );
    assert_eq!(edits.arr().len(), 1);
    let (code, want) = cli(&d.0, &["--stdin", "--stdin-filepath", p], MESSY);
    assert_eq!(code, Some(0));
    assert_eq!(apply(MESSY, edits.arr(), false), want);
    assert!(
        want.contains("\n  def f() {\n"),
        "indent = 2 from the config"
    );

    // range formatting: as --lines; a selection ending at a line start leaves that line
    let edits = srv.result(
        "textDocument/rangeFormatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":3,\"character\":2}},\"end\":{{\"line\":5,\"character\":0}}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}", js(&u)),
    );
    let (_, want) = cli(
        &d.0,
        &["--stdin", "--stdin-filepath", p, "--lines", "4-5"],
        MESSY,
    );
    assert_eq!(apply(MESSY, edits.arr(), false), want);
    assert_ne!(want, MESSY);

    // fix all: as --lint --fix on the same text in the same directory
    let copy = d.write("src/B.groovy", MESSY);
    let (code, _) = cli(&d.0, &["--lint", "--fix", copy.to_str().unwrap()], "");
    assert_eq!(code, Some(0), "everything left on is fixable");
    let fixed = std::fs::read_to_string(&copy).unwrap();
    let range0 = "{\"start\":{\"line\":0,\"character\":0},\"end\":{\"line\":0,\"character\":0}}";
    let actions = srv.result(
        "textDocument/codeAction",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{range0},\"context\":{{\"diagnostics\":[],\"only\":[\"source.fixAll\"]}}}}", js(&u)),
    );
    assert_eq!(actions.arr().len(), 1, "{actions:?}");
    let a = &actions.arr()[0];
    assert_eq!(a.get("kind").str(), Some("source.fixAll.groovyfmt"));
    assert_eq!(a.get("title").str(), Some("Fix all auto-fixable problems"));
    let e = a.get("edit").get("changes").get(&u).arr();
    assert_eq!(apply(MESSY, e, false), fixed);
    assert!(!fixed.contains("import") && !fixed.contains(';'), "{fixed}");

    // a quick fix for the diagnostic under the cursor (and no fix-all when only quickfix)
    let actions = srv.result(
        "textDocument/codeAction",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":1,\"character\":3}},\"end\":{{\"line\":1,\"character\":3}}}},\"context\":{{\"diagnostics\":[],\"only\":[\"quickfix\"]}}}}", js(&u)),
    );
    assert_eq!(actions.arr().len(), 1, "{actions:?}");
    let a = &actions.arr()[0];
    assert_eq!(a.get("kind").str(), Some("quickfix"));
    assert_eq!(
        summary(a.get("diagnostics").arr()),
        [s("UnusedImport", 2, 1, 0, 1, 15)]
    );
    let e = a.get("edit").get("changes").get(&u).arr();
    assert_eq!(
        apply(MESSY, e, false),
        MESSY.replace("import a.Unused\n", "")
    );
    // no kinds asked for: both kinds, the quick fixes first
    let actions = srv.result(
        "textDocument/codeAction",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":9,\"character\":0}},\"end\":{{\"line\":9,\"character\":20}}}},\"context\":{{\"diagnostics\":[]}}}}", js(&u)),
    );
    let kinds: Vec<_> = actions
        .arr()
        .iter()
        .map(|a| a.get("kind").str().unwrap())
        .collect();
    assert_eq!(kinds, ["quickfix", "source.fixAll.groovyfmt"]);

    // the config is read again for each request
    std::fs::write(d.0.join(".groovyfmt.toml"), "indent = 3\n").unwrap();
    let edits = srv.result(
        "textDocument/formatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}", js(&u)),
    );
    assert!(apply(MESSY, edits.arr(), false).contains("\n   def f() {\n"));

    // a change that doesn't parse: errors, and formatting returns nothing
    let broken = "class A {\n  def f() {\n";
    srv.notify(
        "textDocument/didChange",
        &format!("{{\"textDocument\":{{\"uri\":{},\"version\":2}},\"contentChanges\":[{{\"text\":{}}}]}}", js(&u), js(broken)),
    );
    let ds = srv.diagnostics(&u);
    assert_eq!(summary(&ds), [s("ParseError", 1, 1, 10, 1, 11)]);
    let c = d.write("src/C.groovy", broken);
    let (_, syn) = cli(
        &d.0,
        &["--syntax", "--output-format", "json", c.to_str().unwrap()],
        "",
    );
    assert!(
        syn.contains("\"line\":2,\"column\":11,\"end_line\":2,\"end_column\":12"),
        "{syn}"
    );
    assert_eq!(
        ds[0].get("message").str(),
        Some("`{` is never closed at the top level")
    );
    let edits = srv.result(
        "textDocument/formatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}", js(&u)),
    );
    assert_eq!(edits.arr().len(), 0);
    assert_eq!(edits, Value::Arr(vec![]));

    // unknown requests are refused, unknown notifications ignored
    srv.notify("$/cancelRequest", "{\"id\":99}");
    srv.notify("workspace/didChangeConfiguration", "{\"settings\":{}}");
    assert_eq!(summary(&srv.diagnostics(&u)).len(), 1, "republished");
    srv.notify("something/new", "{}");
    let v = srv.request("textDocument/rename", "{}");
    assert_eq!(v.get("error").get("code"), &Value::Num("-32601".into()));

    // close clears the diagnostics
    srv.notify(
        "textDocument/didClose",
        &format!("{{\"textDocument\":{{\"uri\":{}}}}}", js(&u)),
    );
    assert_eq!(srv.diagnostics(&u).len(), 0);
    let edits = srv.result(
        "textDocument/formatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}", js(&u)),
    );
    assert_eq!(edits, Value::Arr(vec![]), "a closed document gets nothing");

    assert_eq!(srv.result("shutdown", "null"), Value::Null);
    let v = srv.request("textDocument/formatting", "{}");
    assert_eq!(v.get("error").get("code"), &Value::Num("-32600".into()));
    srv.notify("exit", "null");
    let (code, err) = srv.finish();
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("panic"), "{err}");
}

#[test]
fn excludes_file_names_and_other_schemes() {
    let d = Dir::new("rules");
    d.write(".groovyfmt.toml", "exclude = [\"gen/**\"]\n");
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");

    // excluded: no diagnostics, no edits
    let gen_path = d.0.join("gen/X.groovy");
    let gen_uri = uri(&gen_path);
    assert_eq!(srv.open(&gen_uri, MESSY).len(), 0);
    let edits = srv.result(
        "textDocument/formatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}", js(&gen_uri)),
    );
    assert_eq!(edits, Value::Arr(vec![]));

    // the Gradle rules follow the file name; percent-encoded names decode
    let script = "repositories {\n    jcenter()\n}\n";
    let gradle = d.0.join("dir with space/build.gradle");
    let codes: Vec<_> = summary(&srv.open(&uri(&gradle), script))
        .into_iter()
        .map(|d| d.0)
        .collect();
    assert_eq!(codes, ["GradleJcenter"]);
    let gradle = d.write("dir with space/build.gradle", script);
    let (_, lint) = cli(
        &d.0,
        &[
            "--lint",
            "--output-format",
            "json",
            gradle.to_str().unwrap(),
        ],
        "",
    );
    assert!(lint.contains("GradleJcenter"), "{lint}");
    let other = d.0.join("dir with space/Other.groovy");
    assert_eq!(srv.open(&uri(&other), script).len(), 0);

    // a broken config: one error at the top, no edits
    d.write("bad/.groovyfmt.toml", "indent = 0\n");
    let bad = uri(&d.0.join("bad/A.groovy"));
    assert_eq!(
        summary(&srv.open(&bad, MESSY)),
        [s("config", 1, 0, 0, 0, 0)]
    );

    // untitled buffers and other schemes are ignored: no diagnostics are published
    srv.notify(
        "textDocument/didOpen",
        &format!("{{\"textDocument\":{{\"uri\":\"untitled:Untitled-1\",\"languageId\":\"groovy\",\"version\":1,\"text\":{}}}}}", js(MESSY)),
    );
    let edits = srv.result(
        "textDocument/formatting",
        "{\"textDocument\":{\"uri\":\"untitled:Untitled-1\"},\"options\":{\"tabSize\":4,\"insertSpaces\":true}}",
    );
    assert_eq!(edits, Value::Arr(vec![]));
    // exit without shutdown
    srv.notify("exit", "null");
    assert_eq!(srv.finish().0, Some(1));
}

#[test]
fn utf8_positions_when_the_client_offers_them() {
    let d = Dir::new("utf8");
    let mut srv = Server::start(&d.0);
    let init = srv.initialize("[\"utf-8\",\"utf-16\"]");
    assert_eq!(
        init.get("capabilities").get("positionEncoding").str(),
        Some("utf-8")
    );
    let path = d.0.join("A.groovy");
    let text = "\tprintln '😀é';\r\n";
    // tab (1) println (7) space (1) ' (1) 😀 (4 bytes) é (2) ' (1): the `;` at byte 17
    assert_eq!(
        summary(&srv.open(&uri(&path), text)),
        [s("UnnecessarySemicolon", 2, 0, 17, 0, 18)]
    );
    let edits = srv.result(
        "textDocument/formatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}", js(&uri(&path))),
    );
    let (_, want) = cli(
        &d.0,
        &["--stdin", "--stdin-filepath", path.to_str().unwrap()],
        text,
    );
    assert_eq!(apply(text, edits.arr(), true), want);
    assert_eq!(srv.result("shutdown", "null"), Value::Null);
    srv.notify("exit", "null");
    assert_eq!(srv.finish().0, Some(0));
}

#[test]
fn normalize_spacing_from_the_config() {
    let d = Dir::new("spacing");
    d.write(".groovyfmt.toml", "normalize_spacing = true\n");
    let text = "def x=1+2\nif(x){\nprintln( x )   \n}\nmap = [a:1,b:2]\n";
    let path = d.0.join("A.groovy");
    let p = path.to_str().unwrap();
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    srv.open(&uri(&path), text);
    let opts = "\"options\":{\"tabSize\":4,\"insertSpaces\":true}";
    let edits = srv.result(
        "textDocument/formatting",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},{opts}}}",
            js(&uri(&path))
        ),
    );
    let (code, want) = cli(&d.0, &["--stdin", "--stdin-filepath", p], text);
    assert_eq!(code, Some(0));
    assert_eq!(apply(text, edits.arr(), false), want);
    assert!(want.starts_with("def x = 1 + 2\n"), "{want}");
    // range formatting, as --lines
    let edits = srv.result(
        "textDocument/rangeFormatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":0,\"character\":0}},\"end\":{{\"line\":0,\"character\":3}}}},{opts}}}", js(&uri(&path))),
    );
    let (_, want) = cli(
        &d.0,
        &["--stdin", "--stdin-filepath", p, "--lines", "1-1"],
        text,
    );
    assert_eq!(apply(text, edits.arr(), false), want);
    assert_ne!(want, text);
    assert_eq!(srv.result("shutdown", "null"), Value::Null);
    srv.notify("exit", "null");
    assert_eq!(srv.finish().0, Some(0));
}

#[test]
fn max_line_length_from_the_config() {
    let d = Dir::new("wrap");
    d.write(".groovyfmt.toml", "max_line_length = 40\n");
    let text = "class A {\ndef f() {\nfoo(alpha, beta, gamma, delta, epsilon)\nx = 1\nbar(alpha, beta, gamma, delta, epsilon)\n}\n}\n";
    let path = d.0.join("A.groovy");
    let p = path.to_str().unwrap();
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    srv.open(&uri(&path), text);
    let opts = "\"options\":{\"tabSize\":4,\"insertSpaces\":true}";
    let edits = srv.result(
        "textDocument/formatting",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},{opts}}}",
            js(&uri(&path))
        ),
    );
    let (code, want) = cli(&d.0, &["--stdin", "--stdin-filepath", p], text);
    assert_eq!(code, Some(0));
    assert_eq!(apply(text, edits.arr(), false), want);
    assert_eq!(
        want.lines().count(),
        text.lines().count() + 12,
        "two lines became seven each: {want}"
    );
    // range formatting, as --lines: the line in the range is wrapped, its pieces taking its
    // place, and every other line stays byte for byte
    let edits = srv.result(
        "textDocument/rangeFormatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":4,\"character\":0}},\"end\":{{\"line\":4,\"character\":3}}}},{opts}}}", js(&uri(&path))),
    );
    let (_, want) = cli(
        &d.0,
        &["--stdin", "--stdin-filepath", p, "--lines", "5-5"],
        text,
    );
    let got = apply(text, edits.arr(), false);
    assert_eq!(got, want);
    assert_eq!(
        got,
        "class A {\ndef f() {\nfoo(alpha, beta, gamma, delta, epsilon)\nx = 1\n        bar(\n            alpha,\n            beta,\n            gamma,\n            delta,\n            epsilon\n        )\n}\n}\n"
    );
    assert_eq!(srv.result("shutdown", "null"), Value::Null);
    srv.notify("exit", "null");
    assert_eq!(srv.finish().0, Some(0));
}

#[test]
fn requests_before_initialize_and_twice_initialized() {
    let d = Dir::new("lifecycle");
    let mut srv = Server::start(&d.0);
    let v = srv.request("textDocument/formatting", "{}");
    assert_eq!(v.get("error").get("code"), &Value::Num("-32002".into()));
    srv.initialize("[]");
    let v = srv.request("initialize", "{}");
    assert_eq!(v.get("error").get("code"), &Value::Num("-32600".into()));
    // a string id is echoed as a string
    srv.send("{\"jsonrpc\":\"2.0\",\"id\":\"x\\\"y\",\"method\":\"shutdown\"}");
    let v = srv.recv();
    assert_eq!(v.get("id").str(), Some("x\"y"));
    // end of input after shutdown, without exit
    assert_eq!(srv.finish().0, Some(0));
}

#[test]
fn invalid_json_gets_a_parse_error_and_the_session_goes_on() {
    let d = Dir::new("badjson");
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let path = d.0.join("A.groovy");
    assert_eq!(
        srv.open(&uri(&path), MESSY).len(),
        6,
        "with the empty catch"
    );
    for bad in [
        "{",
        "{\"jsonrpc\":\"2.0\",\"method\":",
        "\u{0}\u{1}",
        "[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[",
    ] {
        srv.send(bad);
        // the open document is forgotten (the bad message may have been a change to it)
        let mut got_error = false;
        for _ in 0..2 {
            let v = srv.recv();
            if v.get("method").str() == Some("textDocument/publishDiagnostics") {
                assert_eq!(v.get("params").get("diagnostics").arr().len(), 0);
            } else {
                assert_eq!(
                    v.get("error").get("code"),
                    &Value::Num("-32700".into()),
                    "{v:?}"
                );
                assert!(v.get("id").is_null());
                got_error = true;
                break;
            }
        }
        assert!(got_error);
    }
    // not UTF-8
    srv.raw(b"Content-Length: 2\r\n\r\n\xff\xfe");
    assert_eq!(
        srv.recv().get("error").get("code"),
        &Value::Num("-32700".into())
    );
    // valid JSON that isn't a request
    srv.send("[1,2]");
    assert_eq!(
        srv.recv().get("error").get("code"),
        &Value::Num("-32600".into())
    );
    srv.send("{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"shutdown\"}");
    assert_eq!(
        srv.recv().get("error").get("code"),
        &Value::Num("-32600".into())
    );
    let edits = srv.result(
        "textDocument/formatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}", js(&uri(&path))),
    );
    assert_eq!(edits, Value::Arr(vec![]), "forgotten until sent again");
    // the next full change brings it back
    srv.notify(
        "textDocument/didChange",
        &format!(
            "{{\"textDocument\":{{\"uri\":{},\"version\":3}},\"contentChanges\":[{{\"text\":{}}}]}}",
            js(&uri(&path)),
            js(MESSY)
        ),
    );
    assert_eq!(
        srv.diagnostics(&uri(&path)).len(),
        6,
        "with the empty catch"
    );
    let edits = srv.result(
        "textDocument/formatting",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}", js(&uri(&path))),
    );
    assert_eq!(edits.arr().len(), 1);
    assert_eq!(srv.result("shutdown", "null"), Value::Null);
    srv.notify("exit", "null");
    let (code, err) = srv.finish();
    assert_eq!(code, Some(0));
    assert!(!err.contains("panic"), "{err}");
}

#[test]
fn garbage_bytes_end_the_session_cleanly() {
    let d = Dir::new("garbage");
    for junk in [
        &b"\x00\xff\xfe garbage \x1b[2J\r\n\r\n"[..],
        b"Content-Length: banana\r\n\r\n{}",
        b"GET / HTTP/1.1\r\nHost: x\r\n\r\n",
        &[b'A'; 100_000][..],
    ] {
        let mut srv = Server::start(&d.0);
        srv.raw(junk);
        let (code, err) = srv.finish();
        assert_eq!(code, Some(1), "{err}");
        assert!(!err.contains("panic"), "{err}");
    }
}

#[test]
fn private_members_used_in_other_files_match_the_cli_and_follow_saves() {
    let d = Dir::new("elsewhere");
    d.write(".git/HEAD", "");
    let text = "class A {\n    private void run() { }\n    private int count\n}\n";
    let path = d.write("src/A.groovy", text);
    d.write("src/B.groovy", "class B {\n    def f(A a) { a.run() }\n}\n");
    let u = uri(&path);
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let codes = |ds: &[Value]| -> Vec<String> { summary(ds).into_iter().map(|d| d.0).collect() };
    assert_eq!(codes(&srv.open(&u, text)), ["UnusedPrivateField"]);
    let (_, lint) = cli(&d.0, &["--lint", "src/A.groovy"], "");
    assert!(
        lint.contains("UnusedPrivateField") && !lint.contains("UnusedPrivateMethod"),
        "{lint}"
    );
    // B stops using it; a save makes the server look at the other files again
    d.write("src/B.groovy", "class B {\n    def f(A a) { a }\n}\n");
    srv.notify(
        "textDocument/didSave",
        &format!("{{\"textDocument\":{{\"uri\":{}}}}}", js(&u)),
    );
    assert_eq!(
        codes(&srv.diagnostics(&u)),
        ["UnusedPrivateMethod", "UnusedPrivateField"]
    );
    srv.notify("exit", "null");
    srv.finish();
}

/// A fix-all code action's resulting text, if the server offers one.
fn fix_all(srv: &mut Server, u: &str, text: &str) -> Option<String> {
    let range0 = "{\"start\":{\"line\":0,\"character\":0},\"end\":{\"line\":0,\"character\":0}}";
    let actions = srv.result(
        "textDocument/codeAction",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{range0},\"context\":{{\"diagnostics\":[],\"only\":[\"source.fixAll\"]}}}}", js(u)),
    );
    let a = actions.arr().first()?;
    Some(apply(
        text,
        a.get("edit").get("changes").get(u).arr(),
        false,
    ))
}

/// "Fix all" can run on save, when a new variable has no use yet.
#[test]
fn an_unused_variable_has_only_a_quick_fix() {
    let d = Dir::new("on-save");
    let text = "def f() {\n  def x = g()\n  h()\n}\n";
    let path = d.write("A.groovy", text);
    let u = uri(&path);
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    srv.open(&u, text);
    assert_eq!(fix_all(&mut srv, &u, text), None);
    let actions = srv.result(
        "textDocument/codeAction",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":1,\"character\":6}},\"end\":{{\"line\":1,\"character\":6}}}},\"context\":{{\"diagnostics\":[]}}}}", js(&u)),
    );
    assert_eq!(actions.arr().len(), 1, "{actions:?}");
    let a = &actions.arr()[0];
    assert_eq!(a.get("kind").str(), Some("quickfix"));
    let e = a.get("edit").get("changes").get(&u).arr();
    assert_eq!(apply(text, e, false), text.replace("def x = ", ""));
    // with others to fix, those are fixed and it stays
    let text = text.replace("h()", "h();");
    let u = uri(&d.write("B.groovy", &text));
    srv.open(&u, &text);
    let fixed = fix_all(&mut srv, &u, &text);
    assert_eq!(fixed, Some(text.replace(';', "")));
    srv.notify("exit", "null");
    srv.finish();
}

#[test]
fn suppression_comments_apply_to_diagnostics_and_fixes() {
    let d = Dir::new("suppress");
    let text = "import a.Kept // groovyfmt-ignore UnusedImport\nimport a.Gone\n@SuppressWarnings('UnnecessarySemicolon')\ndef f() {\n  g();\n}\nx = 1; // codenarc-disable-line\ny = 2;\n";
    let path = d.write("A.groovy", text);
    let u = uri(&path);
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let ds = srv.open(&u, text);
    assert_eq!(
        summary(&ds),
        [
            s("UnusedImport", 2, 1, 0, 1, 13),
            s("UnnecessarySemicolon", 2, 7, 5, 7, 6),
        ]
    );
    // fix all leaves the suppressed ones alone, as `--lint --fix` does
    let fixed = fix_all(&mut srv, &u, text).unwrap();
    assert_eq!(
        fixed,
        "import a.Kept // groovyfmt-ignore UnusedImport\n@SuppressWarnings('UnnecessarySemicolon')\ndef f() {\n  g();\n}\nx = 1; // codenarc-disable-line\ny = 2\n"
    );
    let copy = d.write("B.groovy", text);
    let (code, _) = cli(&d.0, &["--lint", "--fix", copy.to_str().unwrap()], "");
    assert_eq!(code, Some(0));
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), fixed);
}

/// A `.nf` file is formatted as on the command line.
#[test]
fn nextflow_files_are_formatted() {
    let d = Dir::new("lspnffmt");
    let text = "process a {\n  input:\n  x: Path?\n  script:\n   f( 1 )  \n}\n";
    let path = d.write("main.nf", text);
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let u = uri(&path);
    srv.open(&u, text);
    let params = format!("{{\"textDocument\":{{\"uri\":{}}}}}", js(&u));
    let edits = srv.result("textDocument/formatting", &params);
    let named = ["--stdin", "--stdin-filepath", path.to_str().unwrap()];
    let (code, want) = cli(&d.0, &named, text);
    assert_eq!(code, Some(0));
    assert_eq!(apply(text, edits.arr(), false), want);
    assert_eq!(
        want,
        text.replace("  input", "    input")
            .replace("  x", "    x")
            .replace("  script", "    script")
    );
}

/// Nextflow's types are read in a `.nf` file, by diagnostics and fixes alike.
#[test]
fn nextflow_types_are_read() {
    let d = Dir::new("lspnf");
    let text = "params {\n    a: List<String> = ['é'];\n    b: Path?\n}\n";
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let u = uri(&d.write("main.nf", text));
    let ds = srv.open(&u, text);
    assert_eq!(summary(&ds), [s("UnnecessarySemicolon", 2, 1, 27, 1, 28)]);
    let fixed = fix_all(&mut srv, &u, text).unwrap();
    assert_eq!(fixed, text.replace(';', ""));
    // a syntax error is reported, and nothing about the types
    let u = uri(&d.write("b.nf", ""));
    let ds = srv.open(&u, "a: Path?\nb = (1\n");
    assert_eq!(ds.len(), 1, "{ds:?}");
    let u = uri(&d.write("A.groovy", ""));
    let ds = srv.open(&u, text);
    assert_eq!(ds[0].get("code").str(), Some("ParseError"), "{ds:?}");
}

#[test]
fn the_config_baseline_holds_back_diagnostics_and_fixes() {
    let d = Dir::new("lspbaseline");
    let text = "import a.Old\nx = 1;\n";
    let path = d.write("src/A.groovy", text);
    let (code, _) = cli(&d.0, &["--lint", "--write-baseline=bl.json"], "");
    assert_eq!(code, Some(0));
    d.write(".groovyfmt.toml", "baseline = \"bl.json\"\n");
    let u = uri(&path);
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    assert_eq!(summary(&srv.open(&u, text)), []);
    assert_eq!(fix_all(&mut srv, &u, text), None, "nothing to fix");
    // a new violation is reported, and only it is fixed
    let edited = "import a.Old\nimport b.New\nx = 1;\n";
    srv.notify(
        "textDocument/didChange",
        &format!(
            "{{\"textDocument\":{{\"uri\":{},\"version\":2}},\"contentChanges\":[{{\"text\":{}}}]}}",
            js(&u),
            js(edited)
        ),
    );
    assert_eq!(
        summary(&srv.diagnostics(&u)),
        [s("UnusedImport", 2, 1, 0, 1, 12)]
    );
    assert_eq!(
        fix_all(&mut srv, &u, edited).as_deref(),
        Some("import a.Old\nx = 1;\n")
    );
    // a baseline the config points out of its tree through a symlink is a diagnostic, not
    // a read: the target exists and is a valid baseline, so only containment refuses it
    #[cfg(unix)]
    {
        let outside = Dir::new("lspbaseline-outside");
        std::fs::copy(d.0.join("bl.json"), outside.0.join("x.json")).unwrap();
        std::os::unix::fs::symlink(&outside.0, d.0.join("ci")).unwrap();
        d.write(".groovyfmt.toml", "baseline = \"ci/x.json\"\n");
        srv.notify(
            "textDocument/didChange",
            &format!(
                "{{\"textDocument\":{{\"uri\":{},\"version\":3}},\"contentChanges\":[{{\"text\":{}}}]}}",
                js(&u),
                js(text)
            ),
        );
        let ds = srv.diagnostics(&u);
        assert_eq!(ds.len(), 1, "{ds:?}");
        assert_eq!(ds[0].get("code").str(), Some("baseline"));
        assert!(
            ds[0]
                .get("message")
                .str()
                .is_some_and(|m| m.contains("must stay inside")),
            "{ds:?}"
        );
    }
}

#[test]
fn specs_whose_base_is_in_another_file_are_checked() {
    let d = Dir::new("spockbase");
    d.write(".git/HEAD", "");
    d.write(
        "src/Base.groovy",
        "abstract class Base extends Specification { }\n",
    );
    let text = "class ATest extends Base {\n    def \"f\"() {\n        expect:\n        if (c) {\n            x == 1\n        }\n    }\n}\n";
    let path = d.write("src/ATest.groovy", text);
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let codes: Vec<String> = summary(&srv.open(&uri(&path), text))
        .into_iter()
        .map(|d| d.0)
        .collect();
    assert_eq!(codes, ["SpockUnassertedCondition"]);
    srv.notify("exit", "null");
    srv.finish();
}

/// The CLI's `--lint` lines for the diagnostics `ds` of the file named `name`.
fn as_cli_lines(name: &str, ds: &[Value]) -> Vec<String> {
    ds.iter()
        .map(|d| {
            let start = d.get("range").get("start");
            format!(
                "{name}:{}:{}: {}: {}",
                start.get("line").u32().unwrap() + 1,
                start.get("character").u32().unwrap() + 1,
                d.get("code").str().unwrap(),
                d.get("message").str().unwrap()
            )
        })
        .collect()
}

#[test]
fn diagnostics_and_quick_fixes_go_through_the_cli_pipeline() {
    let d = Dir::new("pipeline");
    d.write(".git/HEAD", "");
    d.write(
        ".groovyfmt.toml",
        "[lint]\ngradle_compile_replacement = \"api\"\n",
    );
    // the config's opt-in fix changes the message, as on the command line
    let gradle = "plugins {\n    id 'java-library'\n}\ndependencies {\n    compile 'a:b:1'\n}\n";
    let build = d.write("build.gradle", gradle);
    // a private member another file of the project uses is not reported
    let a = "class A {\n    private void run() { }\n    private int count\n}\n";
    let a_path = d.write("src/A.groovy", a);
    d.write("src/B.groovy", "class B {\n    def f(A a) { a.run() }\n}\n");
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    for (name, path, text) in [
        ("build.gradle", &build, gradle),
        ("src/A.groovy", &a_path, a),
    ] {
        let ds = srv.open(&uri(path), text);
        let (_, lint) = cli(&d.0, &["--lint", name], "");
        let want: Vec<&str> = lint
            .lines()
            .map(|l| l.strip_suffix(" (fixable)").unwrap_or(l))
            .collect();
        assert_eq!(as_cli_lines(name, &ds), want, "{name}");
    }
    let ds = srv.open(&uri(&build), gradle);
    assert!(
        ds[0]
            .get("message")
            .str()
            .is_some_and(|m| m.contains("use api (`gradle_compile_replacement`)")),
        "{ds:?}"
    );
    // the quick fix names the violation as the diagnostic does
    let range = "{\"start\":{\"line\":4,\"character\":4},\"end\":{\"line\":4,\"character\":4}}";
    let actions = srv.result(
        "textDocument/codeAction",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"range\":{range},\"context\":{{\"diagnostics\":[],\"only\":[\"quickfix\"]}}}}",
            js(&uri(&build))
        ),
    );
    let fix = actions.arr().first().expect("a quick fix");
    assert_eq!(
        fix.get("diagnostics").arr()[0].get("message").str(),
        ds[0].get("message").str()
    );
    srv.notify("exit", "null");
    srv.finish();
}

/// The Gradle rules read the wrapper and the scripts around a build script from disk; a
/// change there that no editor event reports (another tool, `git pull`) is seen on the next
/// lint, as the command line would see it.
#[test]
fn gradle_files_changed_on_disk_are_read_again() {
    let d = Dir::new("gradle-disk");
    let wrapper = |v: &str| {
        d.write(
            "gradle/wrapper/gradle-wrapper.properties",
            &format!(
                "distributionUrl=https\\://services.gradle.org/distributions/gradle-{v}-bin.zip\n"
            ),
        );
    };
    wrapper("8.5");
    d.write("settings.gradle", "include 'sub'\n");
    d.write("build.gradle", "");
    let text = "apply plugin: 'java'\ndependencies {\n    testCompile 'a:b:1'\n}\n";
    let path = d.write("sub/build.gradle", text);
    let u = uri(&path);
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let codes = |ds: &[Value]| -> Vec<String> { summary(ds).into_iter().map(|d| d.0).collect() };
    let reported = ["GradleRemovedConfiguration"];
    assert_eq!(codes(&srv.open(&u, text)), reported);
    let mut version = 1;
    let mut change = |srv: &mut Server| {
        version += 1;
        srv.notify(
            "textDocument/didChange",
            &format!(
                "{{\"textDocument\":{{\"uri\":{},\"version\":{version}}},\"contentChanges\":[{{\"text\":{}}}]}}",
                js(&u),
                js(text)
            ),
        );
        codes(&srv.diagnostics(&u))
    };
    // a wrapper pinning Gradle 6 still has testCompile
    wrapper("6.9.4");
    assert_eq!(change(&mut srv), Vec::<String>::new());
    wrapper("8.5");
    assert_eq!(change(&mut srv), reported);
    // the root script declares it for every subproject, then no longer does
    d.write(
        "build.gradle",
        "subprojects {\n    configurations { testCompile }\n}\n",
    );
    assert_eq!(change(&mut srv), Vec::<String>::new());
    // a root script that can't be read declares nothing, and counts again once it can be
    // (not as root, which reads it anyway)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let root = d.0.join("build.gradle");
        let mode = |m: u32| {
            // past a coarse filesystem clock's tick, so the status-change time moves
            std::thread::sleep(std::time::Duration::from_millis(20));
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(m)).unwrap();
        };
        mode(0o000);
        if std::fs::read(&root).is_err() {
            assert_eq!(change(&mut srv), reported);
            mode(0o644);
            assert_eq!(change(&mut srv), Vec::<String>::new());
        }
        mode(0o644);
    }
    d.write("build.gradle", "");
    assert_eq!(change(&mut srv), reported);
    srv.notify("exit", "null");
    srv.finish();
}

#[test]
fn documents_and_messages_over_the_limits_are_left_alone() {
    let d = Dir::new("limits");
    let u = uri(&d.write("A.groovy", ""));
    let mut srv = Server::start(&d.0);
    srv.initialize("[\"utf-16\"]");
    let doc = format!(
        "{{\"textDocument\":{{\"uri\":{}}},\"options\":{{}}}}",
        js(&u)
    );
    let messy = "import a.B\nclass A {\ndef f() {}\n}\n";
    // a document over 10 MB, the largest file read: no diagnostics and no formatting
    let big = format!("{messy}//{}\n", "x".repeat(10 * 1024 * 1024));
    assert!(srv.open(&u, &big).is_empty());
    assert!(srv.result("textDocument/formatting", &doc).arr().is_empty());
    assert_eq!(srv.open(&u, messy).len(), 1);
    assert!(!srv.result("textDocument/formatting", &doc).arr().is_empty());
    // one that would take the parser minutes: an error at its start, and no formatting (#411)
    let endless = srv.open(&u, &"}-".repeat(32_768));
    assert_eq!(endless.len(), 1);
    assert!(srv.result("textDocument/formatting", &doc).arr().is_empty());
    assert_eq!(srv.open(&u, messy).len(), 1);
    // a message over 64 MB may have changed any document: all are forgotten, not guessed at
    let len = (64 << 20) + 1;
    srv.raw(format!("Content-Length: {len}\r\n\r\n").as_bytes());
    srv.raw(&vec![b' '; len]);
    assert!(srv.diagnostics(&u).is_empty());
    assert!(srv.result("textDocument/formatting", &doc).arr().is_empty());
    // until the client sends it again
    assert_eq!(srv.open(&u, messy).len(), 1);
    srv.result("shutdown", "null");
    srv.notify("exit", "null");
    let (status, err) = srv.finish();
    assert_eq!(status, Some(0), "{err}");
    assert!(err.contains("skipped a message over"), "{err}");
}

#[test]
fn a_change_a_newer_one_replaces_is_not_linted() {
    let d = Dir::new("queued");
    let u = uri(&d.write("A.groovy", ""));
    let mut srv = Server::start(&d.0);
    srv.initialize("[\"utf-16\"]");
    let change = |version: u32, imports: usize| {
        let text = (0..imports)
            .map(|i| format!("import a.B{i}\n"))
            .collect::<String>();
        let body = format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didChange\",\"params\":{{\"textDocument\":{{\"uri\":{},\"version\":{version}}},\"contentChanges\":[{{\"text\":{}}}]}}}}",
            js(&u),
            js(&text)
        );
        format!("Content-Length: {}\r\n\r\n{body}", body.len())
    };
    // the first takes long enough to lint that the rest have arrived when it is done
    let mut all = change(1, 20_000);
    for v in 2..=30 {
        all.push_str(&change(v, 3));
    }
    all.push_str(&change(31, 1));
    srv.raw(all.as_bytes());
    let mut seen = Vec::new();
    loop {
        let v = srv.recv();
        let p = v.get("params");
        let version = p.get("version").u32().unwrap();
        seen.push(version);
        if version == 31 {
            // the last text is the one reported, and the one kept
            assert_eq!(p.get("diagnostics").arr().len(), 1);
            break;
        }
    }
    assert!(seen.len() < 31, "every change was linted: {seen:?}");
    let edits = srv.result(
        "textDocument/formatting",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"options\":{{}}}}",
            js(&u)
        ),
    );
    assert!(edits.arr().is_empty(), "{edits:?}");
    srv.result("shutdown", "null");
    srv.notify("exit", "null");
    assert_eq!(srv.finish().0, Some(0));
}

#[test]
fn a_client_that_resolves_gets_edits_only_when_it_asks() {
    let d = Dir::new("resolve");
    let u = uri(&d.write("src/A.groovy", MESSY));
    let mut srv = Server::start(&d.0);
    let r = srv.result(
        "initialize",
        r#"{"capabilities":{"textDocument":{"codeAction":{"dataSupport":true,"resolveSupport":{"properties":["edit"]}}}}}"#,
    );
    let provider = r.get("capabilities").get("codeActionProvider");
    assert_eq!(provider.get("resolveProvider"), &Value::Bool(true));
    srv.notify("initialized", "{}");
    srv.open(&u, MESSY);
    let ask = format!(
        "{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":1,\"character\":3}},\"end\":{{\"line\":1,\"character\":3}}}},\"context\":{{\"diagnostics\":[]}}}}",
        js(&u)
    );
    let actions = srv.result("textDocument/codeAction", &ask);
    let [one, all] = actions.arr() else {
        panic!("{actions:?}");
    };
    assert!(one.get("edit").is_null() && all.get("edit").is_null());
    let copy = d.write("src/B.groovy", MESSY);
    cli(&d.0, &["--lint", "--fix", copy.to_str().unwrap()], "");
    for (action, want) in [
        (one, MESSY.replace("import a.Unused\n", "")),
        (all, std::fs::read_to_string(&copy).unwrap()),
    ] {
        let r = srv.result("codeAction/resolve", &json::write(action));
        for same in ["title", "kind", "diagnostics", "isPreferred", "data"] {
            assert_eq!(r.get(same), action.get(same), "{same}");
        }
        let e = r.get("edit").get("changes").get(&u).arr();
        assert_eq!(apply(MESSY, e, false), want);
    }
    // a single fix with a mangled place isn't taken for the fix of everything
    let mangled = json::write(one).replace("\"line\":2,\"col\"", "\"line\":2.0,\"col\"");
    assert_ne!(mangled, json::write(one));
    let r = srv.request("codeAction/resolve", &mangled);
    assert_eq!(r.get("error").get("code"), &Value::Num("-32602".into()));
    // a fix there is nothing for says so
    let gone = json::write(one).replace("a.Unused", "a.Other");
    let r = srv.request("codeAction/resolve", &gone);
    assert_eq!(r.get("error").get("code"), &Value::Num("-32803".into()));
    // the document changed since: no edit against text the client no longer has
    srv.notify(
        "textDocument/didChange",
        &format!(
            "{{\"textDocument\":{{\"uri\":{},\"version\":2}},\"contentChanges\":[{{\"text\":\"x = 1\"}}]}}",
            js(&u)
        ),
    );
    srv.diagnostics(&u);
    let r = srv.request("codeAction/resolve", &json::write(one));
    assert_eq!(r.get("error").get("code"), &Value::Num("-32801".into()));
    let r = srv.request("codeAction/resolve", "{\"title\":\"x\"}");
    assert_eq!(r.get("error").get("code"), &Value::Num("-32602".into()));
    srv.result("shutdown", "null");
    srv.notify("exit", "null");
    assert_eq!(srv.finish().0, Some(0));
}

#[cfg(debug_assertions)]
#[test]
fn a_panic_fails_its_request_and_the_session_goes_on() {
    let d = Dir::new("panic");
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let r = srv.request("groovyfmt/panic", "null");
    assert_eq!(r.get("error").get("code"), &Value::Num("-32603".into()));
    let u = uri(&d.0.join("A.groovy"));
    assert_eq!(srv.open(&u, MESSY).len(), 6);
    srv.result("shutdown", "null");
    srv.notify("exit", "null");
    let (code, err) = srv.finish();
    assert_eq!(code, Some(0));
    assert!(err.contains("asked to"), "{err}");
}

#[test]
fn a_baseline_rewritten_on_disk_is_read_again() {
    let d = Dir::new("baseline-again");
    let text = "import a.Old\nx = 1\n";
    let u = uri(&d.write("A.groovy", text));
    cli(&d.0, &["--lint", "--write-baseline=bl.json"], "");
    d.write(".groovyfmt.toml", "baseline = \"bl.json\"\n");
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    assert!(srv.open(&u, text).is_empty());
    assert!(srv.open(&u, text).is_empty(), "from the copy kept");
    let empty = d.write("empty/B.groovy", "x = 1\n");
    let rewrite = [
        "--lint",
        "--write-baseline=empty.json",
        empty.to_str().unwrap(),
    ];
    cli(&d.0, &rewrite, "");
    std::fs::rename(d.0.join("empty.json"), d.0.join("bl.json")).unwrap();
    assert_eq!(srv.open(&u, text).len(), 1);
}

#[test]
fn diagnostics_have_the_config_severities() {
    let d = Dir::new("severity");
    d.write(
        ".groovyfmt.toml",
        "[lint]\nUnusedImport = \"error\"\nUnnecessarySemicolon = \"info\"\nfail_on = \"none\"\n",
    );
    let text = "import a.Unused\ndef x = 1;\ntry { g() } catch (Exception e) {}\n";
    let path = d.write("A.groovy", text);
    let u = uri(&path);
    let mut srv = Server::start(&d.0);
    srv.initialize("[\"utf-16\"]");
    assert_eq!(
        summary(&srv.open(&u, text)),
        [
            s("UnusedImport", 1, 0, 0, 0, 15),
            s("UnnecessarySemicolon", 3, 1, 9, 1, 10),
            s("EmptyCatchBlock", 2, 2, 12, 2, 34),
        ]
    );
    // the diagnostic a quick fix names is the one published
    let actions = srv.result(
        "textDocument/codeAction",
        &format!("{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":0,\"character\":0}},\"end\":{{\"line\":0,\"character\":0}}}},\"context\":{{\"diagnostics\":[],\"only\":[\"quickfix\"]}}}}", js(&u)),
    );
    assert_eq!(
        summary(actions.arr()[0].get("diagnostics").arr()),
        [s("UnusedImport", 1, 0, 0, 0, 15)]
    );
}

/// The definitions at the `^` in `text`, the document `path` as the server has it open:
/// `file:line:character` of each, the file relative to `d`.
fn definitions(srv: &mut Server, d: &Dir, path: &Path, text: &str) -> Vec<String> {
    let v = srv.result("textDocument/definition", &position(path, text));
    let vs = if v.is_null() { &[] } else { v.arr() };
    assert!(v.is_null() || !vs.is_empty(), "null, not an empty list");
    vs.iter().map(|l| location(d, l)).collect()
}

/// The parameters of a request about the `^` in `text`, in UTF-16 units.
fn position(path: &Path, text: &str) -> String {
    let before = &text[..text.find('^').expect("a cursor")];
    let line = before.matches('\n').count();
    let ch = before.rsplit('\n').next().unwrap().encode_utf16().count();
    format!(
        "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{ch}}}}}",
        js(&uri(path))
    )
}

fn location(d: &Dir, l: &Value) -> String {
    let u = l.get("uri").str().unwrap();
    let root = uri(&d.0);
    let rel = u.strip_prefix(&format!("{root}/")).unwrap_or(u);
    let s = l.get("range").get("start");
    format!(
        "{rel}:{}:{}",
        s.get("line").u32().unwrap(),
        s.get("character").u32().unwrap()
    )
}

/// Open `text` without its `^` as the document at `path`.
fn open_at(srv: &mut Server, path: &Path, text: &str) {
    srv.open(&uri(path), &text.replacen('^', "", 1));
}

#[test]
fn a_configuration_for_npm_groovy_lint() {
    let d = Dir::new("npm-config");
    d.write(
        ".groovylintrc.json",
        "{\"rules\": {\"UnusedImport\": \"error\", \"Indentation\": {\"spacesPerIndentLevel\": 2}, \"NoSuchRule\": \"error\"}}",
    );
    let mut srv = Server::start(&d.0);
    srv.initialize("[]");
    let open = |srv: &mut Server, name: &str| {
        srv.notify(
            "textDocument/didOpen",
            &format!(
                "{{\"textDocument\":{{\"uri\":{},\"languageId\":\"groovy\",\"version\":1,\"text\":\"import a.B\\nf();\\n\"}}}}",
                js(&uri(&d.0.join(name)))
            ),
        );
    };
    // what isn't used is said once, for the log
    open(&mut srv, "A.groovy");
    let v = srv.recv();
    assert_eq!(v.get("method").str(), Some("window/logMessage"));
    let message = v.get("params").get("message").str().unwrap().to_string();
    assert!(message.contains("not used"), "{message}");
    assert_eq!(srv.diagnostics(&uri(&d.0.join("A.groovy"))).len(), 1);
    open(&mut srv, "B.groovy");
    assert_eq!(srv.diagnostics(&uri(&d.0.join("B.groovy"))).len(), 1);
    // one that isn't read is a message to show, and the defaults apply
    std::fs::rename(d.0.join(".groovylintrc.json"), d.0.join(".groovylintrc.js")).unwrap();
    open(&mut srv, "C.groovy");
    let v = srv.recv();
    assert_eq!(v.get("method").str(), Some("window/showMessage"));
    assert_eq!(v.get("params").get("type"), &Value::Num("2".into()));
    assert_eq!(srv.diagnostics(&uri(&d.0.join("C.groovy"))).len(), 2);
    // our own wins, and nothing is said
    d.write(".groovyfmt.toml", "[lint]\nUnusedImport = false\n");
    open(&mut srv, "D.groovy");
    assert_eq!(srv.diagnostics(&uri(&d.0.join("D.groovy"))).len(), 1);
}

#[test]
fn a_steps_definition() {
    let d = Dir::new("definition");
    d.write(
        "vars/deployApp.groovy",
        "/* é😀 */ def call(Map a) { }\n\ndef call(String s) { }\ndef rollback() { }\n",
    );
    d.write("vars/log.groovy", "def info(m) { echo m }\n");
    d.write("vars/broken.groovy", "\ndef call( {\n");
    // not steps: not directly in `vars`, not Groovy, another case
    d.write("vars/sub/inner.groovy", "def call() { }\n");
    d.write("vars/deployApp.txt", "help\n");
    d.write("vars/Upper.groovy", "def call() { }\n");
    let mut srv = Server::start(&d.0);
    let caps = srv.initialize("[\"utf-16\"]");
    assert_eq!(
        caps.get("capabilities").get("definitionProvider"),
        &Value::Bool(true)
    );
    let file = d.0.join("ci/Jenkinsfile");
    let call = ["vars/deployApp.groovy:0:14", "vars/deployApp.groovy:2:4"];
    for (text, want) in [
        ("^deployApp(a: 1)\n", &call[..]),
        ("echo '😀'; ^deployApp 'x'\n", &call),
        ("^deployApp.rollback()\n", &call),
        ("deployApp.^rollback()\n", &["vars/deployApp.groovy:3:4"]),
        ("deployApp.^missing()\n", &[]),
        ("^log.info('x')\n", &["vars/log.groovy:0:0"]),
        ("log.^info('x')\n", &["vars/log.groovy:0:4"]),
        ("^broken()\n", &["vars/broken.groovy:0:0"]),
        ("^inner()\n", &[]),
        ("^upper()\n", &[]),
        ("^sh 'make'\n", &[]),
        ("x.^deployApp()\n", &[]),
        ("def deployApp = 1\n^deployApp()\n", &[]),
        ("deployApp^()", &call),
        ("^", &[]),
    ] {
        open_at(&mut srv, &file, text);
        assert_eq!(definitions(&mut srv, &d, &file, text), want, "{text}");
    }
    // a document the server doesn't have, and a request with no position
    let other = d.0.join("Jenkinsfile");
    assert!(definitions(&mut srv, &d, &other, "^deployApp()").is_empty());
    let v = srv.request(
        "textDocument/definition",
        &format!("{{\"textDocument\":{{\"uri\":{}}}}}", js(&uri(&file))),
    );
    assert_eq!(v.get("error").get("code"), &Value::Num("-32602".into()));
    srv.finish();
}

#[test]
fn the_nearest_vars_directory_defines_a_step() {
    let d = Dir::new("definition-vars");
    for lib in ["one", "two"] {
        d.write(&format!("{lib}/vars/build.groovy"), "def call() { }\n");
    }
    d.write("two/vars/only.groovy", "def call() { }\n");
    let mut srv = Server::start(&d.0);
    srv.initialize("[\"utf-16\"]");
    let (one, two) = ("one/vars/build.groovy:0:4", "two/vars/build.groovy:0:4");
    for (file, text, want) in [
        ("one/ci/Jenkinsfile", "^build()\n", &[one][..]),
        ("two/vars/only.groovy", "def call() { ^build() }\n", &[two]),
        // none above it: all of them
        ("Jenkinsfile", "^build()\n", &[one, two]),
        // the nearest `vars` doesn't have it
        (
            "one/Jenkinsfile",
            "^only()\n",
            &["two/vars/only.groovy:0:4"],
        ),
    ] {
        let file = d.0.join(file);
        open_at(&mut srv, &file, text);
        assert_eq!(definitions(&mut srv, &d, &file, text), want, "{text}");
    }
    srv.finish();
}

/// Links in a repository `repo` in `d`: `inside` to a step elsewhere in it, `outside` to one
/// beside it, and the `vars` of `linked`, `git` and `config` to directories beside it, the last
/// two of which look like the root of a project.
#[cfg(unix)]
fn linked_steps(d: &Dir) -> PathBuf {
    use std::os::unix::fs::symlink;
    d.write("out/vars/secret.groovy", "def call() { }\ndef roll() { }\n");
    d.write("out/vars/secret.txt", "secret\n");
    d.write("repo/src/real.groovy", "def call() { }\ndef roll() { }\n");
    d.write("repo/src/real.txt", "Real.\n");
    d.write("repo/lib/vars/outside.groovy", "def call(other) { }\n");
    let repo = d.0.join("repo");
    for dir in ["git", "config"] {
        d.write(
            &format!("out/{dir}/secret.groovy"),
            "def call() { }\ndef roll() { }\n",
        );
        d.write(&format!("out/{dir}/secret.txt"), "secret\n");
    }
    d.write("out/config/.groovyfmt.toml", "");
    std::fs::create_dir_all(d.0.join("out/git/.git")).unwrap();
    for dir in [".git", "vars", "linked", "git", "config"] {
        std::fs::create_dir_all(repo.join(dir)).unwrap();
    }
    for (to, link) in [
        ("../src/real.groovy", "vars/inside.groovy"),
        ("../src/real.txt", "vars/inside.txt"),
        ("../../out/vars/secret.groovy", "vars/outside.groovy"),
        ("../../out/vars/secret.txt", "vars/outside.txt"),
        ("../../out/vars", "linked/vars"),
        ("../../out/git", "git/vars"),
        ("../../out/config", "config/vars"),
    ] {
        symlink(to, repo.join(link)).unwrap();
    }
    repo
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_repository_defines_no_step() {
    let d = Dir::new("definition-links");
    let repo = linked_steps(&d);
    let mut srv = Server::start(&repo);
    srv.initialize("[\"utf-16\"]");
    for (file, text, want) in [
        (
            "Jenkinsfile",
            "^inside()\n",
            &["repo/vars/inside.groovy:0:4"][..],
        ),
        (
            "Jenkinsfile",
            "inside.^roll()\n",
            &["repo/vars/inside.groovy:1:4"],
        ),
        ("Jenkinsfile", "^outside()\n", &[]),
        ("Jenkinsfile", "outside.^roll()\n", &[]),
        ("linked/Jenkinsfile", "^secret()\n", &[]),
        ("linked/Jenkinsfile", "secret.^roll()\n", &[]),
        ("git/Jenkinsfile", "^secret()\n", &[]),
        ("git/Jenkinsfile", "secret.^roll()\n", &[]),
        ("config/Jenkinsfile", "^secret()\n", &[]),
        ("config/Jenkinsfile", "secret.^roll()\n", &[]),
    ] {
        let file = repo.join(file);
        open_at(&mut srv, &file, text);
        assert_eq!(definitions(&mut srv, &d, &file, text), want, "{text}");
    }
    srv.finish();
}

#[test]
fn an_open_document_defines_a_step_as_it_is_in_the_editor() {
    let d = Dir::new("definition-open");
    let step = d.write("lib a/vars/step.groovy", "def call() { }\n");
    let file = d.0.join("Jenkinsfile");
    let mut srv = Server::start(&d.0);
    srv.initialize("[\"utf-16\"]");
    open_at(&mut srv, &file, "^step()\n");
    let at = |srv: &mut Server| definitions(srv, &d, &file, "^step()\n");
    assert_eq!(at(&mut srv), ["lib%20a/vars/step.groovy:0:4"]);
    // unsaved changes
    srv.open(&uri(&step), "\n\nint call() { }\n");
    assert_eq!(at(&mut srv), ["lib%20a/vars/step.groovy:2:4"]);
    // one not on disk yet, nearer
    srv.open(&uri(&d.0.join("vars/step.groovy")), "\ndef call() { }\n");
    assert_eq!(at(&mut srv), ["vars/step.groovy:1:4"]);
    srv.finish();
    // a step made on disk is found after a save
    let mut srv = Server::start(&d.0);
    srv.initialize("[\"utf-16\"]");
    open_at(&mut srv, &file, "^late()\n");
    let at = |srv: &mut Server| definitions(srv, &d, &file, "^late()\n");
    assert!(at(&mut srv).is_empty());
    d.write("lib a/vars/late.groovy", "def call() { }\n");
    srv.notify(
        "textDocument/didSave",
        &format!("{{\"textDocument\":{{\"uri\":{}}}}}", js(&uri(&file))),
    );
    srv.diagnostics(&uri(&file));
    assert_eq!(at(&mut srv), ["lib%20a/vars/late.groovy:0:4"]);
    srv.finish();
}

/// As `definitions`, the references. `None` for `null`.
fn references(
    srv: &mut Server,
    d: &Dir,
    path: &Path,
    text: &str,
    declaration: bool,
) -> Option<Vec<String>> {
    let p = position(path, text);
    let p = p.strip_suffix('}').unwrap();
    let v = srv.result(
        "textDocument/references",
        &format!("{p},\"context\":{{\"includeDeclaration\":{declaration}}}}}"),
    );
    (!v.is_null()).then(|| v.arr().iter().map(|l| location(d, l)).collect())
}

#[test]
fn a_steps_references() {
    let d = Dir::new("references");
    let step = "def call(a) { roll() }\ndef call(a, b) { call(a) }\ndef roll() { }\n";
    let deploy = d.write("vars/deploy.groovy", step);
    d.write("vars/other.groovy", "def call() {\n  deploy 'x'\n}\n");
    d.write("ci/a.jenkinsfile", "echo \"é😀 ${x ? deploy(1) : 2}\"\n");
    d.write("ci/shadow.groovy", "def f(deploy) { deploy() }\n");
    d.write("ci/broken.groovy", "deploy(\n");
    d.write("build.gradle", "deploy()\n");
    d.write("src/A.groovy", "class A { def f(s) { s.deploy() } }\n");
    let file = d.write("Jenkinsfile", "// as on disk\ndeploy()\n");
    let mut srv = Server::start(&d.0);
    let caps = srv.initialize("[\"utf-16\"]");
    assert_eq!(
        caps.get("capabilities").get("referencesProvider"),
        &Value::Bool(true)
    );
    let text = "^deploy()\ndeploy.roll()\nsh 'x'\n";
    open_at(&mut srv, &file, text);
    let uses = [
        "Jenkinsfile:0:0",
        "Jenkinsfile:1:0",
        "ci/a.jenkinsfile:0:16",
        "vars/deploy.groovy:1:17",
        "vars/other.groovy:1:2",
    ];
    let decls = ["vars/deploy.groovy:0:4", "vars/deploy.groovy:1:4"];
    let found = references(&mut srv, &d, &file, text, false).unwrap();
    assert_eq!(found, uses);
    let found = references(&mut srv, &d, &file, text, true).unwrap();
    assert_eq!(found, [&decls[..], &uses].concat());
    // from the declaration
    let at_call = step.replacen("call", "^call", 1);
    open_at(&mut srv, &deploy, &at_call);
    let found = references(&mut srv, &d, &deploy, &at_call, false).unwrap();
    assert_eq!(found, uses);
    assert_eq!(definitions(&mut srv, &d, &deploy, &at_call), decls);
    let at_roll = step.replacen("def roll", "def ^roll", 1);
    let found = references(&mut srv, &d, &deploy, &at_roll, false).unwrap();
    assert_eq!(found, ["Jenkinsfile:1:7", "vars/deploy.groovy:0:14"]);
    let other = "deploy()\ndeploy.^roll()\nsh 'x'\n";
    let found = references(&mut srv, &d, &file, other, true).unwrap();
    assert_eq!(
        found,
        [
            "vars/deploy.groovy:2:4",
            "Jenkinsfile:1:7",
            "vars/deploy.groovy:0:14"
        ]
    );
    // not a step, or none of this project's
    let sh = "deploy()\ndeploy.roll()\n^sh 'x'\n";
    assert_eq!(references(&mut srv, &d, &file, sh, true), None);
    let (_, log) = srv.finish();
    assert!(log.contains("in 1 files that don't parse"), "{log}");
}

#[test]
fn references_are_to_the_step_of_the_same_library() {
    let d = Dir::new("references-vars");
    for lib in ["one", "two"] {
        d.write(&format!("{lib}/vars/build.groovy"), "def call() { }\n");
        d.write(&format!("{lib}/Jenkinsfile"), "build()\n");
    }
    d.write("Jenkinsfile", "build()\n");
    let mut srv = Server::start(&d.0);
    srv.initialize("[\"utf-16\"]");
    let file = d.0.join("one/Jenkinsfile");
    open_at(&mut srv, &file, "^build()\n");
    assert_eq!(
        references(&mut srv, &d, &file, "^build()\n", false).unwrap(),
        // the one outside both may be either
        ["Jenkinsfile:0:0", "one/Jenkinsfile:0:0"]
    );
    srv.finish();
}

#[test]
fn too_many_files_to_search_is_an_error_not_a_partial_list() {
    let d = Dir::new("references-cap");
    d.write("vars/build.groovy", "def call() { }\n");
    let file = d.0.join("Jenkinsfile");
    let mut srv = Server::start(&d.0);
    srv.initialize("[\"utf-16\"]");
    open_at(&mut srv, &file, "^build()\n");
    // with these two, 2,000 files
    for i in 0..1_998 {
        d.write(&format!("jobs/{i}.groovy"), "build()\n");
    }
    let found = references(&mut srv, &d, &file, "^build()\n", false).unwrap();
    assert_eq!(found.len(), 1_999);
    d.write("jobs/one-more.groovy", "build()\n");
    srv.notify(
        "textDocument/didSave",
        &format!("{{\"textDocument\":{{\"uri\":{}}}}}", js(&uri(&file))),
    );
    srv.diagnostics(&uri(&file));
    let v = srv.request("textDocument/references", &position(&file, "^build()\n"));
    assert_eq!(v.get("error").get("code"), &Value::Num("-32803".into()));
    let (_, log) = srv.finish();
    assert!(log.contains("over 2000 files mention build"), "{log}");
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_repository_has_no_references() {
    let d = Dir::new("references-links");
    let repo = linked_steps(&d);
    d.write("repo/Jenkinsfile", "inside()\noutside()\n");
    for dir in ["linked", "git", "config"] {
        d.write(&format!("repo/{dir}/Jenkinsfile"), "secret()\n");
    }
    let mut srv = Server::start(&repo);
    srv.initialize("[\"utf-16\"]");
    for (file, text, want) in [
        (
            "Jenkinsfile",
            "^inside()\noutside()\n",
            Some(vec![
                "repo/vars/inside.groovy:0:4".to_string(),
                "repo/Jenkinsfile:0:0".to_string(),
            ]),
        ),
        ("Jenkinsfile", "inside()\n^outside()\n", None),
        ("linked/Jenkinsfile", "^secret()\n", None),
        ("git/Jenkinsfile", "^secret()\n", None),
        ("config/Jenkinsfile", "^secret()\n", None),
    ] {
        let file = repo.join(file);
        open_at(&mut srv, &file, text);
        assert_eq!(references(&mut srv, &d, &file, text, true), want, "{text}");
    }
    srv.finish();
}

/// The text of a hover at the `^` in `text`.
fn hover(srv: &mut Server, file: &Path, text: &str) -> Option<String> {
    open_at(srv, file, text);
    let v = srv.result("textDocument/hover", &position(file, text));
    let c = v.get("contents");
    assert!(v.is_null() || c.get("kind").str() == Some("plaintext"));
    c.get("value").str().map(str::to_string)
}

#[cfg(unix)]
#[test]
fn a_steps_help_is_a_file_in_the_repository() {
    use std::os::unix::fs::symlink;
    let d = Dir::new("hover-links");
    let repo = linked_steps(&d);
    d.write("repo/vars/half.groovy", "def call() { }\n");
    symlink("../../out/vars/secret.txt", repo.join("vars/half.txt")).unwrap();
    d.write("repo/vars/pipe.groovy", "def call() { }\n");
    let pipe = repo.join("vars/pipe.txt");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let mut srv = Server::start(&repo);
    srv.initialize("[\"utf-16\"]");
    for (file, text, want) in [
        ("Jenkinsfile", "^inside()\n", Some("def call()\n\nReal.")),
        ("Jenkinsfile", "^half()\n", Some("def call()")),
        ("Jenkinsfile", "^pipe()\n", Some("def call()")),
        ("Jenkinsfile", "^outside()\n", None),
        ("Jenkinsfile", "outside.^roll()\n", None),
        ("linked/Jenkinsfile", "^secret()\n", None),
        ("git/Jenkinsfile", "^secret()\n", None),
        ("config/Jenkinsfile", "^secret()\n", None),
    ] {
        let got = hover(&mut srv, &repo.join(file), text);
        assert_eq!(got.as_deref(), want, "{text}");
    }
    srv.finish();
}

#[test]
fn a_steps_help() {
    let d = Dir::new("hover");
    let step = "@NonCPS\ndef call(Map a = [:]) { }\nvoid call(String s) { }\ndef roll(x) { }\n";
    d.write("vars/deploy.groovy", step);
    d.write("vars/deploy.txt", "\nDeploys <b>it</b>. é😀\n\n");
    d.write("vars/plain.groovy", "def call() { }\n");
    d.write("vars/log.groovy", "def info() { }\n");
    d.write("vars/broken.groovy", "def call( {\n");
    d.write("vars/broken.txt", "Help.\n");
    d.write("vars/long.groovy", "def info() { }\n");
    d.write("vars/long.txt", &format!("a{}", "é".repeat(10_000)));
    let mut srv = Server::start(&d.0);
    let caps = srv.initialize("[\"utf-16\"]");
    assert_eq!(
        caps.get("capabilities").get("hoverProvider"),
        &Value::Bool(true)
    );
    let file = d.0.join("Jenkinsfile");
    let mut hover = |text: &str| hover(&mut srv, &file, text);
    let both = "def call(Map a = [:])\nvoid call(String s)\n\nDeploys <b>it</b>. é😀";
    assert_eq!(hover("^deploy a: 1\n").as_deref(), Some(both));
    assert_eq!(hover("^deploy.roll()\n").as_deref(), Some(both));
    assert_eq!(hover("deploy.^roll()\n").as_deref(), Some("def roll(x)"));
    assert_eq!(hover("^plain()\n").as_deref(), Some("def call()"));
    assert_eq!(hover("^broken()\n").as_deref(), Some("Help."));
    assert_eq!(hover("^log.info()\n"), None);
    assert_eq!(hover("^sh 'x'\n"), None);
    assert_eq!(hover("def deploy = 1\n^deploy()\n"), None);
    let long = hover("^long.info()\n").unwrap();
    assert_eq!(long, format!("a{}...", "é".repeat(8_191)));
    srv.finish();
}
