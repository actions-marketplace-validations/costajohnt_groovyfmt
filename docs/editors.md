# Editors

Editors use groovyfmt in one of two ways. A language server client runs `groovyfmt --lsp`. Any other editor pipes the buffer through `groovyfmt --stdin`.

## Language server

`groovyfmt --lsp` is a language server on stdin and stdout. An editor that speaks the Language Server Protocol gets these from the same binary the CLI uses:

- formatting, of the whole file and of a selection
- parse errors and lint violations as you type
- go to definition, find references and hover for the steps of a Jenkins shared library ([below](#jenkins-shared-library-steps))
- the `--lint --fix` fixes as code actions: "Fix all auto-fixable problems" (kind `source.fixAll.groovyfmt`) and a quick fix per fixable violation. An unused variable gets only the quick fix, as "Fix all" can run on save, when a new variable has no use yet

How it treats documents:

- Each document gets the config `--stdin-filepath` would find for its path, read again on every request, so an edited `.groovyfmt.toml` applies right away. Without one, that is a `.groovylintrc.json` ([npm-groovy-lint's configuration](configuration.md#npm-groovy-lints-configuration)). What of it isn't used goes to the client's log once, and one that isn't read (`.groovylintrc.js`) is shown as a warning.
- An excluded file gets no diagnostics and no edits.
- A buffer that doesn't parse gets its parse errors and no edits.
- `--config` and `--indent` apply as on the command line.
- Only `file:` documents are served, so an unsaved buffer with no path gets nothing.
- It never writes a file. The edits go back to the client, which applies them.
- A change is linted once, for the diagnostics and the fixes offered, and not at all when a newer change is already waiting. A request for the fixes is then answered with "content modified". A config whose [patterns](lint.md#what-a-project-rules-out) take seconds delays the diagnostics, and any request after the change, by that long.
- It honors the config's lint [baseline](lint.md#baseline).

It is a formatter and linter server first. There is no completion or rename, and nothing covers classes, fields, variables or other methods.

### Jenkins shared library steps

In a repository with a `vars` directory, go to definition on a step's name opens the file that defines it:

- On `deployApp`, in `deployApp(...)`, `deployApp env: 'prod'`, `deployApp { }` or `deployApp.rollback()`: every `call` method at the top level of `vars/deployApp.groovy`, or the start of the file if it has none or doesn't parse.
- On `rollback` in `deployApp.rollback()`: every top-level method of that name in the file.

In the step's own file it also works on a call of one of the file's top-level methods by name (`rollback()`). It has no answer there if a step has that name too.

Find references works from the same places, and from the name of a `call` or other top-level method in a `vars` file:

- For a step: its uses in the project, `deployApp` in `deployApp.rollback()` included, and the calls of `call` in its own file.
- For another method: `deployApp.rollback()` in the project, and `rollback()` in the step's own file.
- A use counts when go to definition from it leads to the same file. Files that don't parse are left out, and the server's log says how many.
- If over 2,000 files hold the step's name, the request fails and the log says so.

Hover shows the signatures that go to definition leads to. For a step it adds the text of `vars/deployApp.txt`, the help Jenkins shows, as plain text and up to 16 KB, unless that file is a link out of the project.

Which file defines a step:

- Only `.groovy` files directly in a `vars` directory do. The one in the nearest `vars` beside or above the calling file wins. If none of those has the step, every match in the project is an answer. If that file is a link out of the project, there is no answer.
- The project is the nearest directory above the file with a `.git` or a groovyfmt config. Outside one there are no answers.
- A file open in the editor counts as it is there, saved or not.

A name gets no answer when it is, or may be, something else:

- a variable, parameter, method or class of that name in the file, or a script variable set anywhere in it (`deployApp = ...`)
- a static import of everything in a class (`import static com.example.Util.*`), which may bring in a method of that name
- a name after a dot (`script.deployApp()`), a map key or text in a string
- code in a class, which can't call steps by name
- a directive of a declarative pipeline, such as `matrix { }` or `agent { docker { } }`
- anything in a `.gradle` file, or in a file that doesn't parse

Steps from another repository (`@Library('x')`), built-in steps and plugin steps have no answer either.

### Neovim

Neovim 0.11 or later, with the built-in client:

```lua
vim.lsp.config("groovyfmt", {
  cmd = { "groovyfmt", "--lsp" },
  filetypes = { "groovy" },
  root_markers = { ".groovyfmt.toml", "groovyfmt.toml", ".git" },
})
vim.lsp.enable("groovyfmt")
```

`vim.lsp.buf.format()` formats. `vim.lsp.buf.code_action({ context = { only = { "source.fixAll" } }, apply = true })` applies the fixes.

### VS Code

The groovyfmt extension (`groovyfmt.groovyfmt`, source in [`editors/vscode`](../editors/vscode)) starts the language server with no setup. It covers `*.groovy`, `*.gvy`, `*.gy`, `*.gsh`, `*.gradle`, `*.jenkinsfile`, `Jenkinsfile`, `Jenkinsfile.*`, `Jenkinsfile_*`, `Jenkinsfile-*`, `*-Jenkinsfile`, `*_Jenkinsfile` and `*.jenkins`, alongside VS Code's built-in Groovy support or any other Groovy, Gradle or Jenkins extension.

It runs `groovyfmt.path` if set, else the workspace's npm package (`node_modules`), else `groovyfmt` on `PATH`. With none of those, it offers to download the release matching its own version, checked against the SHA-256 checksums that release of the extension carries (taken from the archives when the release was built). In an untrusted workspace it ignores `groovyfmt.path` from workspace settings and `node_modules`, and a relative `groovyfmt.path` in user settings is refused. Its [README](../editors/vscode/README.md) has the details.

Install it from the [Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=groovyfmt.groovyfmt) or with `code --install-extension groovyfmt.groovyfmt`. Editors that use Open VSX instead (VSCodium, Cursor) don't have it there yet; install the `.vsix` attached to a [release](https://github.com/costajohnt/groovyfmt/releases) with **Extensions: Install from VSIX...** or `code --install-extension groovyfmt-<version>.vsix`.

Format on save is `editor.formatOnSave`. To apply the lint fixes on save too:

```json
"[groovy]": {
  "editor.defaultFormatter": "groovyfmt.groovyfmt",
  "editor.formatOnSave": true,
  "editor.codeActionsOnSave": { "source.fixAll.groovyfmt": "explicit" }
}
```

### IntelliJ IDEA, Android Studio and other JetBrains IDEs

The groovyfmt plugin (plugin id `groovyfmt`, vendor `groovyfmt`, source in [`editors/jetbrains`](../editors/jetbrains)) starts the language server through [LSP4IJ](https://plugins.jetbrains.com/plugin/23257-lsp4ij), Red Hat's open source language server client, which it depends on. It runs in any IDE based on IntelliJ Platform 2024.2 or later, Community Edition and Android Studio included, and covers the same files as the VS Code extension, by file name, alongside the bundled Groovy and Gradle support and any Jenkins plugin. Diagnostics and quick fixes (each fixable violation, and "Fix all auto-fixable problems") appear as you type. **Code | Reformat with groovyfmt** formats the file.

By default **Reformat Code** keeps the IDE's own Groovy formatter, since replacing it without asking would change what a familiar shortcut does. The setting **Use groovyfmt for Reformat Code** (Settings | Tools | groovyfmt) hands Reformat Code to groovyfmt. Format on save is then the IDE's own **Actions on Save | Reformat code**.

It looks for groovyfmt in the same order as the VS Code extension. A path set for the project in `.idea/groovyfmt.xml` comes first, then the IDE-wide path, which must be absolute, then the project's `node_modules`, then `PATH`. The project's path and `node_modules` count only in a trusted project, so in a project the IDE opened in safe mode nothing from the project decides which binary runs. With none of those, a release build of the plugin offers to download the release matching its own version, checked against the SHA-256 checksums packaged into the plugin. Its [README](../editors/jetbrains/README.md) has the details.

Until it is on JetBrains Marketplace, install LSP4IJ from the Marketplace, then the `groovyfmt-jetbrains-<version>.zip` attached to a [release](https://github.com/costajohnt/groovyfmt/releases) with **Settings | Plugins | ⚙ | Install Plugin from Disk...**.

#### LSP4IJ alone

With LSP4IJ installed, groovyfmt also runs as an LSP4IJ user-defined language server, with no groovyfmt plugin. In **Settings | Languages & Frameworks | Language Servers**, add a server with **+**:

- **Server** tab: name `groovyfmt`, command `/path/to/groovyfmt --lsp` (the full path: an IDE started from the Dock or a launcher may not see your shell's `PATH`).
- **Mappings** tab, **File name patterns**: the patterns `*.groovy;*.gvy;*.gy;*.gsh;*.gradle;*.jenkinsfile;*.jenkins;Jenkinsfile;Jenkinsfile.*;Jenkinsfile_*;Jenkinsfile-*;*-Jenkinsfile;*_Jenkinsfile` with the **Language ID** `groovy`.
- **Configuration** tab, **Client**: `{"format": {"existingFormatterOverrideable": true}}` if Reformat Code should run groovyfmt in place of the IDE's Groovy formatter. Without it, Reformat Code runs groovyfmt only in files the IDE has no formatter for.

Diagnostics, quick fixes and Reformat Code then come from groovyfmt. The plugin's integration tests run this setup, as LSP4IJ 0.30.1 creates it, in IntelliJ IDEA Community 2024.2. It runs whatever binary the command names, in every project, trusted or not, and nothing downloads groovyfmt for you.

#### Without a language server

In an IDE older than 2024.2, run groovyfmt on the file itself.

- To format on save, open Settings, Tools, File Watchers, and add a watcher for Groovy files with program `groovyfmt` and arguments `$FilePath$`.
- To format on demand, add an External Tool (Settings, Tools, External Tools) with program `groovyfmt`, arguments `$FilePath$` and working directory `$ProjectFileDir$`, then bind it to a key.

Either way the file is named explicitly, so `exclude` patterns are honored.

### Helix

Helix knows Groovy, `*.gradle` and Jenkinsfiles, and has no Groovy language server by default. In `languages.toml`:

```toml
[language-server.groovyfmt]
command = "groovyfmt"
args = ["--lsp"]

[[language]]
name = "groovy"
language-servers = ["groovyfmt"]
auto-format = true
```

### Zed

Zed can't add a language server from settings alone. It starts the ones its extensions declare. The [Groovy extension](https://github.com/valentinegb/zed-groovy) declares a server named `groovy`; point that server at groovyfmt in `settings.json` (this replaces the extension's own server):

```json
"lsp": {
  "groovy": { "binary": { "path": "/usr/local/bin/groovyfmt", "arguments": ["--lsp"] } }
},
"languages": {
  "Groovy": { "formatter": "language_server", "format_on_save": "on" }
}
```

## Formatting through stdin

Without a language server client, call `groovyfmt --stdin`. It prints nothing and exits 2 when it can't format the buffer, so a parse error never replaces the buffer's code.

Add `--stdin-filepath <path>` (it requires `--stdin`) to tell groovyfmt which file the buffer belongs to.

- The config is then found by walking up from that file's directory, as for a file named on the command line, instead of from the working directory.
- The path names the buffer in error messages.
- If the path matches `exclude`, the buffer comes back unchanged with exit 0.
- The file doesn't have to exist yet.

### Neovim with conform.nvim

[conform.nvim](https://github.com/stevearc/conform.nvim):

```lua
require("conform").setup({
  formatters = {
    groovyfmt = { command = "groovyfmt", args = { "--stdin", "--stdin-filepath", "$FILENAME" } },
  },
  formatters_by_ft = { groovy = { "groovyfmt" } },
})
```

### VS Code with Custom Local Formatters

[Custom Local Formatters](https://marketplace.visualstudio.com/items?itemName=jkillian.custom-local-formatters):

```json
"customLocalFormatters.formatters": [
  { "command": "groovyfmt --stdin", "languages": ["groovy"] }
]
```

## Linting through stdin

`groovyfmt --lint --stdin --stdin-filepath <path>` reports the violations in stdin, as `groovyfmt --lint <path>` would if the file held that text: with that path's config and baseline, in any [output format](output-formats.md), and with the same exit status, except under `--strict`: for a path that `exclude` matches it is 0 here, and 1 for `groovyfmt --lint --strict <path>`, which then finds no file. The file need not exist, and nothing is written.

```console
$ groovyfmt --lint --stdin --stdin-filepath app/build.gradle < buffer
app/build.gradle:3:5: GradleJcenter: ...
```

- The path decides more than the config: the Gradle rules apply to `*.gradle`, and the Jenkins rules to a `Jenkinsfile`. Without `--stdin-filepath` the text is called `<stdin>`, takes the working directory's config, and gets no rule that goes by the file's name.
- An excluded path reports nothing and exits 0.
- Text that doesn't parse is skipped, as a file is: exit 0, or 1 with `--strict`, which also says where. `--output-format json` lists the places either way.
- It only reports. `--fix` works on files; the language server offers fixes for a buffer.
