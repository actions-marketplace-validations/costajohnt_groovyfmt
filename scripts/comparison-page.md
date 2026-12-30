# groovyfmt and npm-groovy-lint on {{projects}} projects

What happens when a project that uses [npm-groovy-lint](https://github.com/nvuillam/npm-groovy-lint) runs groovyfmt with the same configuration? This page compares the two on {{projects}} public repositories that have a `.groovylintrc.json`: what they report, what their fixes do, and how long they take.

groovyfmt {{groovyfmt}} and npm-groovy-lint 19.0.3 (CodeNarc 3.7.0, Java {{java}}, Node {{node}}) each ran with the project's own configuration, as it is in the repository. The numbers are from {{date}}.

## In short

A project can switch if it can do without what is in the second point. [Where npm-groovy-lint is better](#where-npm-groovy-lint-is-better) has the whole list.

- **What stays:** {{stays}}% of npm-groovy-lint's {{reports}} reports. groovyfmt makes {{same}} of them on the same line and with the same severity. For {{layout stays}} more, which are on layout, `groovyfmt --check` fails. The [first table](#reports) has the rest, of which {{theirs}} are errors of npm-groovy-lint or CodeNarc.
- **What goes:** npm-groovy-lint compiles each file and reports what doesn't compile. groovyfmt reports only errors in the syntax. It doesn't run rules written in Groovy and doesn't read a `.groovylintrc.js` or `.groovylintrc.yml`. Of npm-groovy-lint's {{their rules}} rules none is missing: {{rules of the same name}} have a groovyfmt rule of the same name, and the formatter covers {{rules for the formatter}} on layout.
- **Fixes:** npm-groovy-lint fixes more. {{left after-ngl1}} reports are left after its `--fix`, and {{left after-gff}} after groovyfmt's and formatting. After npm-groovy-lint's fixes {{no longer parses}} of {{fix files}} files no longer parse, after groovyfmt's none.
- **Time:** linting all projects one after another took groovyfmt {{total groovyfmt}}, and npm-groovy-lint {{total server}} with its server already running. See [time and memory](#time-and-memory).

## Reports

Both read {{files}} files. npm-groovy-lint alone reads {{files only npm-groovy-lint}}, in a source directory named `build`, and groovyfmt alone {{files only groovyfmt}}, with names such as `Jenkinsfile.release` or `deploy.jenkins`.

{{reports table}}

{{ours table}}

Reports are matched by file, rule and line. One with the same file, rule, line and message counts once, for both tools: npm-groovy-lint follows links, and one project has links to its own directories, whose files it reads twice. A report within 25 lines counts as the same on another line.

### Layout

npm-groovy-lint reports layout line by line, with rules such as Indentation. `groovyfmt --lint` doesn't: `groovyfmt --check` fails for a file that isn't formatted, and `groovyfmt` formats it. Of the {{layout all}} reports on layout, in {{layout projects}} projects, {{layout the line is in the diff}} are on a line that groovyfmt changes, and {{layout the file is flagged}} on another line of a file that `--check` flags. {{layout not formatted at all}} are in `.nf` files, which groovyfmt lints but doesn't format, and {{layout not flagged}} are in files that it leaves as they are.

`--check` is the stricter of the two. In these projects it also flags {{layout others}} files without a report on layout. A project that turns it on has to format once.

### Left out or added on purpose

{{purpose table}}

### CodeNarc or npm-groovy-lint is wrong

Reports that only npm-groovy-lint has:

{{theirs table}}

Reports that only groovyfmt has:

{{theirs missed table}}

npm-groovy-lint compiles each file on its own to find errors. A class of another file or library can then look like an error, which npm-groovy-lint shows as NglParseError. groovyfmt only reads the syntax, and has no such reports.

A `void` method that returns a value doesn't compile in Groovy. Jenkins rewrites the methods of a pipeline first, so there it works. groovyfmt reports it with its own rule VoidMethodReturnsValue, and not in a pipeline.

### groovyfmt is wrong or misses something

{{misses table}}

A source directory named `build` is taken for a build's output and skipped. It is read when it is named: `groovyfmt --lint build`.

## Severity and exit status

groovyfmt gives a rule the severity that npm-groovy-lint gives it. In all {{shared}} places where both report a rule, it is the same. (A place is a line, so these are fewer than the reports: a line can have several of one rule.) With the same `--failon`, this is how many projects pass and fail:

{{exits table}}

The rules behind the last two columns: {{why only npm-groovy-lint fails}} where only npm-groovy-lint fails, and {{why only groovyfmt fails}} where only groovyfmt does.

## Fixes

Each tool's fixes ran on a copy of the projects, {{fix files}} files in all. Then each result was parsed with Groovy {{groovy versions}}, the strings in the syntax trees were compared, and npm-groovy-lint counted the reports that were left.

{{fixes table}}

A 0 here is about these files and not a promise. A review with small programs, written to break groovyfmt's fixes, found rare cases that no longer compiled afterwards. One was in a rule that is on by default: an empty last `default:;` of a `switch` lost its `;`. The cases it found are repaired in this version.

`groovyfmt --lint --fix` changes what lint reports, and `groovyfmt` the layout, so the third column is the one to compare. The fourth has `normalize_spacing = true` in the configuration, which is off by default. After 0.34.0 the third column does that too: `normalize_spacing` is then on where the project's configuration has the main rules on spaces on.

npm-groovy-lint leaves fewer reports than groovyfmt's third column. {{unread gone}} of the reports it no longer has are in the files that no longer parse, which CodeNarc can't check. {{spacing left}} of those that groovyfmt leaves are on spaces, while `normalize_spacing` is off. `npm-groovy-lint --fix` also applies its rules for layout and quotes when the configuration doesn't name them, as its source says.

Not counting the files that no longer parse, these rules have fewer reports after npm-groovy-lint's fixes than after groovyfmt's with `normalize_spacing`:

{{only theirs table}}

And these have fewer after groovyfmt's:

{{only ours table}}

- UnnecessaryToString: groovyfmt reports `String s = x.toString()` and doesn't fix it, unless `x` is a string. When `x` is null, `x.toString()` is `'null'` and `String s = x` is null.
- TrailingWhitespace and ConsecutiveBlankLines: what is left is in strings over several lines. groovyfmt keeps their spaces and blank lines, because they are the string's text.
- UnnecessaryGroovyImport: groovyfmt only reports it. The import can be what makes its class win over one of the same name in the package, which one file can't show.
- InsecureRandom: npm-groovy-lint replaces `new Random()` by `new SecureRandom()`. groovyfmt only reports it, as the two are not the same: one can repeat its numbers from a seed.
- AssignmentInConditional: npm-groovy-lint replaces `=` by `==`. groovyfmt only reports it.

Fixes can also bring a file reports it didn't have. These rules have more afterwards than before:

{{more table}}

groovyfmt writes `key: value` in a map, whatever SpaceAroundMapEntryColon asks for. One project asks for a space before the colon. Versions after 0.34.0 do as the rule's options say.

### What the fixes change besides

Each of these is a file of a few lines in [scripts/comparison-cases](../scripts/comparison-cases), written for this page. The changes shown are what `npx npm-groovy-lint@19.0.3 --fix` makes of them. groovyfmt's fixes leave each of them a file that parses.

These no longer parse afterwards. All {{no longer parses}} files have one of these causes: with only that change undone, each parses again.

`<=` in a line that gets spaces around another operator, {{cause less-or-equal}} files:

{{case less-or-equal}}

`toString()` after `?.`, {{cause safe-to-string}} files:

{{case safe-to-string}}

`new ArrayList()` with more calls on its line, {{cause nested-new}} file:

{{case nested-new}}

A string over several lines with `//` in its last line, {{cause triple-quotes}} file. The next `"""` is changed in place of its end:

{{case triple-quotes}}

An escaped quote at the end of a string, {{cause escaped-quote}} file:

{{case escaped-quote}}

These still parse, and do something else.

A match in a condition, {{changed `==~` in place of `=~`}} places. `n` is compared, no longer set:

{{case match-in-condition}}

A string over several lines, after another one with an escape code, {{changed values are no longer filled in}} file. `${name}` is no longer filled in:

{{case values-in-string}}

Text in strings over several lines, {{changed other spaces or line breaks}} files. Spaces at the end of a line, blank lines or the indent change. In a shell script this mostly doesn't matter, and in an expected value it can. In one more file, `import` lines inside such a string were taken out.

{{case text-in-string}}

groovyfmt leaves the text of such strings alone. The {{gf have a string that was not there}} files in its column have `'a' + 'b'` joined into one string, or `jcenter()` replaced by `mavenCentral()`, as JCenter is shut down.

## Time and memory

Each project was linted three times, and the table has the median. The machine is a Linux virtual machine with {{cores}} {{cpu}} cores and {{memory}} GB, and did nothing else. Java had 2 GB.

The smallest, the middle and the largest project are those by lines, and the slowest is the one that npm-groovy-lint with its server takes longest for.

{{time table}}

{{memory table}}

npm-groovy-lint starts a server on its first run, which stays for later ones. The column for it has runs with that server already up and no file changed in between, so that it can use its cache: its best case. The first run with it took up to {{server first}}. The memory is of all processes together, the server's included.

## Where npm-groovy-lint is better

- It compiles the code, so it can report a class that doesn't exist, or a wrong type in code with `@CompileStatic`. groovyfmt never does. In these projects npm-groovy-lint had {{compile reports}} such reports that groovyfmt lacks, and we found [none that was an error of the project](#codenarc-or-npm-groovy-lint-is-wrong).
- It runs rules written in Groovy, and reads its configuration from JavaScript and YAML too. groovyfmt runs no code of a project and reads only the JSON forms. It warns when it leaves out one of the others.
- Its fixes leave fewer reports, as the [tables above](#fixes) show. It fixes UnnecessaryToString, UnnecessaryGroovyImport, InsecureRandom and AssignmentInConditional, which groovyfmt mostly only reports.
- It has a rule, with options, for each part of the layout, and can fix one alone. groovyfmt formats in one style with few options.
- It fixes the layout of `.nf` files. groovyfmt lints them and doesn't format them.
- It reads some files with Nextflow's typed syntax (`params { input: Path }`), for which groovyfmt has a syntax error: 4 of 661 public `.nf` files ([#396](https://github.com/costajohnt/groovyfmt/issues/396)).
- It reads a source directory named `build`, which groovyfmt skips unless it is named.
- It checks the length of lines in a file that isn't valid Groovy. groovyfmt reports only the syntax error there.
- It reports each name in a declaration such as `int m, n`. groovyfmt's UnusedVariable misses some when the declaration has a type ([#426](https://github.com/costajohnt/groovyfmt/issues/426)).
- Its CodeNarc has {{rules of codenarc}} rules, some of them not in npm-groovy-lint's own list of {{their rules}}. groovyfmt has nothing for {{rules left out}} of these:
{{no rule list}}

groovyfmt has {{rules}} rules, its own included. A rule of the same name can differ in what it reports, as [above](#left-out-or-added-on-purpose). One that needs the type of an expression from another file or a library can't be exact in groovyfmt, and reports less.

## How this was made

[scripts/compare-npm-groovy-lint.py](../scripts/compare-npm-groovy-lint.py) made every number in the tables. It says how to run it.

- The projects are public ones with a `.groovylintrc.json`. They aren't a random sample.
- Every report that only one tool has was put into a group by a pattern written after reading reports of that kind. The groups are a judgement, and somebody else may draw the line between "on purpose" and "wrong" elsewhere.
- npm-groovy-lint ran without network, with `@Grab` turned off (`-Dgroovy.grape.enable=false`) and with 2 GB of memory for Java. With `@Grab` on, CodeNarc failed on a file that uses it and npm-groovy-lint showed neither reports nor an error, so the setting is in npm-groovy-lint's favour.
- "Still parses" means that Groovy reads the file. Nothing was compiled or run, so a fix that changes what a program does is only found where a string changed.

## The repositories

{{repositories table}}
