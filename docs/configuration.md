# Configuration

## The config file

Every key is optional:

```toml
indent = 4                  # spaces per block level, 1 to 16
continuation_indent = 8     # arguments, literals, continued lines (default: same as indent)
use_tabs = false            # true: indent with tabs, one per indent level
indent_after_labels = false # true: indent Spock when:/then: blocks under their label
normalize_spacing = false   # true: also fix the spaces between tokens within a line
map_entry_colon = "after"   # with it, `key: value`; or "before", "both" or "none"
max_line_length = 120       # wrap longer lines where that is safe, 40 to 400 (default: no wrapping)
exclude = ["generated/**", "**/*.gsh"] # skip these files and directories
baseline = ".groovyfmt-baseline.json"   # lint reports only what isn't in it

[lint]                      # rule = true/false or a severity; unlisted rules keep their default
UnnecessaryGString = true
UnusedImport = false
DeadCode = "error"          # on, as "error", "warning" (the same as true) or "info"
UnusedVariable = { ignoreVariableNames = "tmp*", severity = "info" } # on, with the rule's options
extends = ["recommended"]   # the presets to start from: also "all", "gradle", "jenkins", "spock"
fail_on = "info"            # --lint exits 1 from this severity up; "none": never
gradle_compile_replacement = "implementation" # or "api": lets --fix replace Gradle's removed `compile`
```

- `normalize_spacing`, `map_entry_colon` and `max_line_length` are described in [formatting](formatting.md).
- `baseline`, the `[lint]` rule names and [presets](lint.md#presets), [severities](lint.md#severity-and-the-exit-status) and [options](lint.md#options) are described in [lint](lint.md), and so is `gradle_compile_replacement` ([fixing](lint.md#fixing)). `"api"` needs the `java-library` plugin, which makes the `api` configuration: in a file that applies only `java` or `application`, `compile` is reported but not fixed.

Unknown keys, unknown presets, unknown options of a rule, and rule names within two edits of a known one, are errors, so a typo can't silently do nothing. A rule name groovyfmt doesn't know otherwise (one a newer version added) is a warning and is ignored, so a config written for a newer groovyfmt still works with an older one; with `--strict` it is an error. A `.groovyfmt.toml` in a git repository that is a symlink must point inside the repository (for a submodule, the superproject). A config file can only fail the run when groovyfmt reaches a file or directory it governs. `-v` prints each config in use.

## Migrating from CodeNarc

`groovyfmt --import-codenarc` reads a CodeNarc configuration (ruleset XML, a Groovy ruleset, `codenarc.properties`, or npm-groovy-lint's `.groovylintrc.json` or `.groovylintrc.yml`) and prints the `[lint]` table that carries it over. What it can't carry over follows as comments. It writes nothing, so redirect the output to start a config:

```console
$ groovyfmt --import-codenarc config/codenarc/codenarc.groovy > .groovyfmt.toml
```

`indent` is set from the `spacesPerIndentLevel` of the Indentation rule, when that is a whole number from 1 to 16. `normalize_spacing` is set where the [main rules on spaces](lint.md#rules-on-spaces) are on, and `map_entry_colon` from the options of SpaceAroundMapEntryColon. [Lint](lint.md#migrating-from-codenarc) describes what it reads and reports.

## Which config applies

Each file is governed by the nearest `.groovyfmt.toml` or `groovyfmt.toml` found by walking up from that file's own directory, wherever groovyfmt runs from. With `--stdin-filepath`, the walk starts from that path's directory.

- `groovyfmt --check ../proj` uses `proj`'s config.
- One run from a repository root formats a subproject with its own config by that config.
- A nested config replaces its parent's completely. Nothing is merged, so repeat any settings the subproject should keep.
- The walk doesn't stop at the repository root. A config in a directory above the checkout (a shared workspace directory, a home directory) applies too. `-v` shows which one is used.
- Files with no config above them use [npm-groovy-lint's configuration](#npm-groovy-lints-configuration) if there is one, else the defaults.
- `--config <file>` skips discovery and applies that one file to everything. It takes a `.groovylintrc.json` or a `.groovylintrc.yml` too.
- `--indent` overrides the indent of whichever config applies.
- `--rules`, and `--stdin` without `--stdin-filepath`, use the config for the current directory.

## npm-groovy-lint's configuration

A project with a `.groovylintrc.json` (or `.yml`, or `.yaml`) and no `.groovyfmt.toml` needs no other config: groovyfmt reads that file, as if `--import-codenarc` had converted it. Its `rules`, severities (npm-groovy-lint's own where it names none), options and `extends` presets apply, the rulesets in `codenarcRulesets`, the indentation, and the spaces: where it has the main [rules on spaces](lint.md#rules-on-spaces) on, formatting does `normalize_spacing`. `LineLength` stays a lint rule: it doesn't make the formatter wrap lines.

- A `.groovyfmt.toml` or `groovyfmt.toml` in the file's directory, or in any directory above it, always wins, even over a `.groovylintrc.json` that is nearer. An empty `.groovyfmt.toml` gives groovyfmt's defaults.
- Without one, the nearest directory with a file that npm-groovy-lint would use counts. In one directory these names are tried in this order: `.groovylintrc.json`, `.groovylintrc.js`, `.groovylintrc.cjs`, `.groovylintrc.yml`, `.groovylintrc.yaml`, `.groovylintrc`, and `package.json` if it has a `groovylintConfig`.

| in a directory | in its parent | the directory's files use |
|---|---|---|
| `.groovylintrc.json` | `.groovyfmt.toml` | `.groovyfmt.toml` |
| `.groovyfmt.toml` | `.groovylintrc.json` | `.groovyfmt.toml` |
| `.groovylintrc.json` | `.groovylintrc.json` | their own |
| both | anything | `.groovyfmt.toml` |

- The JSON and YAML forms are read. A `.js` or `.cjs` file is code, which groovyfmt doesn't run. A `.groovylintrc` without an ending is found but not read, as npm-groovy-lint 19 itself stops at it with an error. For one of these the defaults apply, and a warning on stderr names the file. With `--strict` it is an error. Convert it to `.groovylintrc.json`, or write a `.groovyfmt.toml`.
- What groovyfmt can't do doesn't fail the run. After the results, `--lint` prints one line on stderr for each such file, with how many of its rules and settings aren't used: rules groovyfmt doesn't have or that need type information, and those on spaces where only a few of them are on. `groovyfmt --import-codenarc .groovylintrc.json` lists them all.
- `--lint` also takes `*.nf` files, as npm-groovy-lint does. They are never formatted ([Nextflow](usage.md#nextflow)).
- Indentation, TrailingWhitespace, ConsecutiveBlankLines, FileEndsWithoutNewline and the rules on spaces have no lint rule, as formatting covers them. Where the file turns one on, `--lint` says so in one line on stderr, once per run. Run `groovyfmt --check` next to `--lint` to have them in CI. It is stricter: it fails on any file that isn't formatted.
- An `extends` that isn't one of npm-groovy-lint's presets, or a ruleset that can't be read, leaves out all of its rules. That line is then a warning, and with `--strict` an error.
- A file that isn't valid JSON or YAML, or is over 1 MiB, is an error. In YAML, so is more than one document, a key that is there twice, a tag that isn't one of YAML's own (`!!js/function`), nesting deeper than 64, and aliases that copy over 1 MiB. A symlink must point inside the repository; outside git there is none, and a config that is a symlink is read wherever it points. Rulesets are read only from inside the file's directory ([limits](lint.md#limits)). Nothing is fetched.
- It doesn't mark a project, as a `.groovyfmt.toml` does. `UnusedPrivateMethod`, `UnusedPrivateField` and the Spock rules look through the project's other files. That stays the directory with `.git` or a `.groovyfmt.toml`, the nearest one above the file. So a converted file can change the reports of these rules in a subdirectory of a repository, or outside git.
- groovyfmt's own rules, on Gradle, Jenkins and Spock for example, keep their defaults, and any violation fails the run. To change either, convert the file to a `.groovyfmt.toml`.

## exclude

`exclude` patterns are relative to the directory holding the config file, whatever directory groovyfmt runs from.

They match whole paths. `*` and `?` stay within one path segment, and `**` spans any number of segments. A matching directory is skipped with everything under it, including any config inside it. So `vendor` skips only the top-level `vendor`, `**/vendor` skips one at any depth, and `src/*.groovy` doesn't reach into `src/main/`.

A nested config's `exclude` applies only inside its own directory. Whether that directory is searched at all is up to the config above it. That holds for files named on the command line, `--stdin-filepath`, and runs from inside the excluded directory too. Pass `--config` to format such a directory anyway.

Excludes also apply to files named on the command line (pre-commit passes them that way) and to `--stdin-filepath`.

## Indentation

`continuation_indent = 8` matches IntelliJ's default and most Grails projects written in it. On OpenBoxes it cuts the first-run diff from 723 files to 453, and what remains is mostly trailing whitespace and runs of blank lines.

`use_tabs = true` writes leading indentation as tabs. Indents are worked out in columns as usual, with a tab `indent` columns wide, and each full tab width becomes a tab.

- With the default `continuation_indent` (the same as `indent`), a continued line gets one more tab than the line it continues.
- `continuation_indent = 8` with `indent = 4` gives it two.
- A `continuation_indent` that isn't a multiple of `indent` leaves the remainder as spaces after the tabs.

On spring-boot, which indents with tabs, `use_tabs = true` cuts the first-run diff from 762 files to 95. What remains is mostly missing final newlines, runs of blank lines and a few files that are indented with spaces.

Spock specs come in two styles. By default the statements of a `given:` / `when:` / `then:` block stay level with the label, as in Spock's documentation. `indent_after_labels = true` puts them one level deeper. In grails-core about half the specs use each style, so pick the one the project already uses before the first run.

## Finding the settings that fit

`groovyfmt --suggest-style [PATH]...` finds the settings that fit existing code before the first run. It formats every file in memory, writing nothing, under six styles:

- the defaults
- `indent = 2`
- `use_tabs = true`
- `continuation_indent = 8`
- `indent = 2` with `continuation_indent = 4`
- `use_tabs = true` with `continuation_indent = 8`

On stdout it prints the config lines for the style that leaves the most files unchanged, ready to paste into `.groovyfmt.toml` in place of any indent settings already there. On stderr it prints a table of how many files and lines each style would change.

A tie goes to the style that changes fewer lines, then to the defaults, then to the style with fewer settings. Everything else in the config applies as usual (`exclude`, `indent_after_labels`). `--indent` can't be combined with it, and it exits 2 when there are no files or none of them can be formatted. It ignores `max_line_length`.

```console
$ groovyfmt --suggest-style
  style                                        files   lines
  defaults                                       445   33891
* indent = 2                                     113    8036
  use_tabs = true                                448   34175
  continuation_indent = 8                        445   33898
  indent = 2, continuation_indent = 4            176    9050
  continuation_indent = 8, use_tabs = true       448   34175
files: files changed, of 454 (4 skipped under every style); lines: lines changed; in 0.82s
# suggested by groovyfmt --suggest-style: 337 of 454 files unchanged
indent = 2
```
