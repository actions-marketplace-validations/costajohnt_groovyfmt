# groovyfmt and npm-groovy-lint on 27 projects

What happens when a project that uses [npm-groovy-lint](https://github.com/nvuillam/npm-groovy-lint) runs groovyfmt with the same configuration? This page compares the two on 27 public repositories that have a `.groovylintrc.json`: what they report, what their fixes do, and how long they take.

groovyfmt 0.34.0 and npm-groovy-lint 19.0.3 (CodeNarc 3.7.0, Java 21.0.13.1, Node 24.24.0) each ran with the project's own configuration, as it is in the repository. The numbers are from 2026-12-29.

## In short

A project can switch if it can do without what is in the second point. [Where npm-groovy-lint is better](#where-npm-groovy-lint-is-better) has the whole list.

- **What stays:** 89% of npm-groovy-lint's 12,704 reports. groovyfmt makes 6,657 of them on the same line and with the same severity. For 4,657 more, which are on layout, `groovyfmt --check` fails. The [first table](#reports) has the rest, of which 650 are errors of npm-groovy-lint or CodeNarc.
- **What goes:** npm-groovy-lint compiles each file and reports what doesn't compile. groovyfmt reports only errors in the syntax. It doesn't run rules written in Groovy and doesn't read a `.groovylintrc.js` or `.groovylintrc.yml`. Of npm-groovy-lint's 390 rules none is missing: 368 have a groovyfmt rule of the same name, and the formatter covers 22 on layout.
- **Fixes:** npm-groovy-lint fixes more. 6,168 reports are left after its `--fix`, and 6,927 after groovyfmt's and formatting. After npm-groovy-lint's fixes 11 of 4,571 files no longer parse, after groovyfmt's none.
- **Time:** linting all projects one after another took groovyfmt 0.84 s, and npm-groovy-lint 151 s with its server already running. See [time and memory](#time-and-memory).

## Reports

Both read 4,554 files. npm-groovy-lint alone reads 17, in a source directory named `build`, and groovyfmt alone 121, with names such as `Jenkinsfile.release` or `deploy.jenkins`.

| Reports of npm-groovy-lint |  |
|---|---:|
| Both report it on the same line | 6,657 |
| On layout: `groovyfmt --check` does this | 4,704 |
| Both report it, on another line | 23 |
| CodeNarc or npm-groovy-lint is wrong | 650 |
| Left out on purpose | 592 |
| groovyfmt has no rule for it | 0 |
| In a directory named `build`, which groovyfmt skips | 76 |
| groovyfmt misses it | 2 |
| All | 12,704 |

| Reports only groovyfmt has |  |
|---|---:|
| CodeNarc misses it | 372 |
| A rule of groovyfmt's own | 31 |
| In a file that npm-groovy-lint does not read | 30 |
| Reported on purpose | 2 |

Reports are matched by file, rule and line. One with the same file, rule, line and message counts once, for both tools: npm-groovy-lint follows links, and one project has links to its own directories, whose files it reads twice. A report within 25 lines counts as the same on another line.

### Layout

npm-groovy-lint reports layout line by line, with rules such as Indentation. `groovyfmt --lint` doesn't: `groovyfmt --check` fails for a file that isn't formatted, and `groovyfmt` formats it. Of the 4,704 reports on layout, in 6 projects, 4,542 are on a line that groovyfmt changes, and 115 on another line of a file that `--check` flags. 40 are in `.nf` files, which groovyfmt lints but doesn't format, and 7 are in files that it leaves as they are.

`--check` is the stricter of the two. In these projects it also flags 246 files without a report on layout. A project that turns it on has to format once.

### Left out or added on purpose

| What | Reports |
|---|---:|
| A property of a Spock spec, the usual way to set up what a feature uses | 104 |
| The columns of a Spock data table | 77 |
| `@Library(...) _` | 67 |
| A block with only a comment is not empty | 44 |
| A script's top-level variable | 38 |
| A Spock feature named "create ..." | 36 |
| A break after a return or throw in a switch | 34 |
| A script's @Field is a field, not a variable | 32 |
| An import in a file with a star import may be needed | 32 |
| A script is not a class to annotate | 30 |
| An unused variable whose name is a word in a string, which can be code | 20 |
| A variable that is only set counts as used | 17 |
| An annotated private member may be used by what reads the annotation | 11 |
| An unused private member whose name is a word in a string, or in a class that computes names | 8 |
| The last statement of a closure or method, whose value is returned | 6 |
| A part of `def (a, b) = ...` | 5 |
| An assignment in parentheses of its own | 5 |
| Comparisons in a Spock spec are not calls | 5 |
| `isEmpty()` is not a property of a list | 4 |
| An escaped `\${x}` is meant | 4 |
| A `return` without a value | 3 |
| An assignment that is not the answer of the closure | 3 |
| `def x = x` copies a script variable | 2 |
| `!!` is for DoubleNegative | 1 |
| A block whose header takes several lines is reported too | 1 |
| A class with an interface, which may be the Comparable | 1 |
| A hashCode without equals, in a class with a parent | 1 |
| A setter call in a closure is reported too | 1 |
| An unused import that is there twice has one report as unused | 1 |
| The name is in the method, as text | 1 |

### CodeNarc or npm-groovy-lint is wrong

Reports that only npm-groovy-lint has:

| What | Reports |
|---|---:|
| NglParseError: a class of another file or library is taken for an error | 446 |
| NglParseError: names that Nextflow accepts | 98 |
| Numbers the configuration ignores as a JSON list ([0, 1]) | 68 |
| A private member that other code of the project uses | 19 |
| NglParseError: a void method that returns a value, in a Jenkins pipeline, where that works | 9 |
| Imports in a string | 3 |
| An import that @Grab stands for | 2 |
| The value of a lambda | 2 |
| 'false' is taken for the same as false | 1 |
| NglParseError: Hubitat's #include | 1 |
| A trait, which cannot hold a serialVersionUID | 1 |

Reports that only groovyfmt has:

| What | Reports |
|---|---:|
| CodeNarc cannot read the file and runs only its rules on lines | 277 |
| A script's static @Field is missed | 49 |
| The import's name is only a part of another word | 38 |
| A variable whose only use is in its own value, where Groovy does not know it yet | 5 |
| A `new Date()` in an argument of a call | 2 |
| A parameter of a constructor | 1 |

npm-groovy-lint compiles each file on its own to find errors. A class of another file or library can then look like an error, which npm-groovy-lint shows as NglParseError. groovyfmt only reads the syntax, and has no such reports.

A `void` method that returns a value doesn't compile in Groovy. Jenkins rewrites the methods of a pipeline first, so there it works. groovyfmt reports it with its own rule VoidMethodReturnsValue, and not in a pipeline.

### groovyfmt is wrong or misses something

| What | Reports |
|---|---:|
| A rule on lines, in a file that is not Groovy | 2 |

A source directory named `build` is taken for a build's output and skipped. It is read when it is named: `groovyfmt --lint build`.

## Severity and exit status

groovyfmt gives a rule the severity that npm-groovy-lint gives it. In all 6,476 places where both report a rule, it is the same. (A place is a line, so these are fewer than the reports: a line can have several of one rule.) With the same `--failon`, this is how many projects pass and fail:

| `--failon` | both fail | both pass | only npm-groovy-lint fails | only groovyfmt fails |
|---|---:|---:|---:|---:|
| error | 13 | 7 | 7 | 0 |
| warning | 23 | 3 | 0 | 1 |
| info | 24 | 1 | 0 | 2 |

The rules behind the last two columns: NglParseError, UnusedVariable where only npm-groovy-lint fails, and GradleJcenter, ParameterReassignment, UnnecessarySetter, UnusedImport where only groovyfmt does.

## Fixes

Each tool's fixes ran on a copy of the projects, 4,571 files in all. Then each result was parsed with Groovy 3.0.25 and 4.0.33, the strings in the syntax trees were compared, and npm-groovy-lint counted the reports that were left.

|  | `npm-groovy-lint --fix` | `groovyfmt --lint --fix` | and then `groovyfmt` | with `normalize_spacing` |
|---|---:|---:|---:|---:|
| files changed | 2,509 | 441 | 2,465 | 2,873 |
| no longer parses with Groovy 3.0.25 | 11 | 0 | 0 | 0 |
| no longer parses with Groovy 4.0.33 | 11 | 0 | 0 | 0 |
| text of a string, or the name of a method, is another | 220 | 3 | 3 | 3 |
| a second run changes it again | 57 | 0 | 0 | 0 |
| reports left, of 12,704 | 6,168 | 11,065 | 6,927 | 6,498 |
| of these on layout, of 4,704 | 67 | 4,697 | 538 | 102 |

A 0 here is about these files and not a promise. A review with small programs, written to break groovyfmt's fixes, found rare cases that no longer compiled afterwards. One was in a rule that is on by default: an empty last `default:;` of a `switch` lost its `;`. The cases it found are repaired in this version.

`groovyfmt --lint --fix` changes what lint reports, and `groovyfmt` the layout, so the third column is the one to compare. The fourth has `normalize_spacing = true` in the configuration, which is off by default. After 0.34.0 the third column does that too: `normalize_spacing` is then on where the project's configuration has the main rules on spaces on.

npm-groovy-lint leaves fewer reports than groovyfmt's third column. 436 of the reports it no longer has are in the files that no longer parse, which CodeNarc can't check. 473 of those that groovyfmt leaves are on spaces, while `normalize_spacing` is off. `npm-groovy-lint --fix` also applies its rules for layout and quotes when the configuration doesn't name them, as its source says.

Not counting the files that no longer parse, these rules have fewer reports after npm-groovy-lint's fixes than after groovyfmt's with `normalize_spacing`:

| Rule | before | after npm-groovy-lint | after groovyfmt |
|---|---:|---:|---:|
| InsecureRandom | 11 | 2 | 11 |
| UnnecessaryGroovyImport | 53 | 34 | 41 |
| AssignmentInConditional | 5 | 0 | 5 |
| ConsecutiveBlankLines | 20 | 1 | 6 |
| DuplicateImport | 17 | 0 | 3 |
| NoTabCharacter | 8 | 0 | 3 |
| TrailingWhitespace | 678 | 0 | 3 |
| UnnecessaryToString | 9 | 0 | 3 |
| SpaceAfterOpeningBrace | 7 | 0 | 1 |
| SpaceAroundOperator | 309 | 2 | 3 |
| SpaceBeforeClosingBrace | 7 | 0 | 1 |

And these have fewer after groovyfmt's:

| Rule | before | after npm-groovy-lint | after groovyfmt |
|---|---:|---:|---:|
| ImportFromSamePackage | 84 | 83 | 0 |
| IfStatementBraces | 26 | 26 | 0 |
| Indentation | 3513 | 58 | 43 |
| UnnecessaryBigDecimalInstantiation | 15 | 15 | 4 |
| ExplicitLinkedHashMapInstantiation | 7 | 7 | 1 |
| SpaceAfterNotOperator | 5 | 5 | 0 |
| CouldBeElvis | 6 | 6 | 2 |
| ImplicitReturnStatement | 4 | 4 | 0 |
| InvertedIfElse | 3 | 3 | 0 |
| ConsecutiveStringConcatenation | 2 | 2 | 0 |
| UnnecessaryCallForLastElement | 2 | 2 | 0 |
| ClosureAsLastMethodParameter | 1 | 1 | 0 |
| ConfusingTernary | 2 | 2 | 1 |
| DuplicateStringLiteral | 223 | 223 | 222 |
| NglParseError | 569 | 569 | 568 |

- UnnecessaryToString: groovyfmt reports `String s = x.toString()` and doesn't fix it, unless `x` is a string. When `x` is null, `x.toString()` is `'null'` and `String s = x` is null.
- TrailingWhitespace and ConsecutiveBlankLines: what is left is in strings over several lines. groovyfmt keeps their spaces and blank lines, because they are the string's text.
- UnnecessaryGroovyImport: groovyfmt only reports it. The import can be what makes its class win over one of the same name in the package, which one file can't show.
- InsecureRandom: npm-groovy-lint replaces `new Random()` by `new SecureRandom()`. groovyfmt only reports it, as the two are not the same: one can repeat its numbers from a seed.
- AssignmentInConditional: npm-groovy-lint replaces `=` by `==`. groovyfmt only reports it.

Fixes can also bring a file reports it didn't have. These rules have more afterwards than before:

| Rule | before | after npm-groovy-lint | after groovyfmt |
|---|---:|---:|---:|
| LineLength | 729 | 759 | 762 |
| UnusedVariable | 341 | 343 | 341 |
| GStringExpressionWithinString | 181 | 182 | 181 |
| SpaceAroundMapEntryColon | 0 | 0 | 44 |

groovyfmt writes `key: value` in a map, whatever SpaceAroundMapEntryColon asks for. One project asks for a space before the colon. Versions after 0.34.0 do as the rule's options say.

### What the fixes change besides

Each of these is a file of a few lines in [scripts/comparison-cases](../scripts/comparison-cases), written for this page. The changes shown are what `npx npm-groovy-lint@19.0.3 --fix` makes of them. groovyfmt's fixes leave each of them a file that parses.

These no longer parse afterwards. All 11 files have one of these causes: with only that change undone, each parses again.

`<=` in a line that gets spaces around another operator, 3 files:

```diff
-for (int i=0; i<=1; i++){
+for (int i = 0; i< = 1; i++) {
```

`toString()` after `?.`, 5 files:

```diff
-    String id = args[2]?.toString()
+    String id = args[2]?
```

`new ArrayList()` with more calls on its line, 1 file:

```diff
-    m.put('b', null); m.put('rg', new ArrayList()); m.put('n', 0); return m
+    m.put('b', null); m.put('rg', []; return m
```

A string over several lines with `//` in its last line, 1 file. The next `"""` is changed in place of its end:

```diff
-    String a = """{"x":[{"y":"1",
+    String a = '''{"x":[{"y":"1",
-    String b = """{"x":[
+    String b = '''{"x":[
-    ]}"""
+    ]}'''
```

An escaped quote at the end of a string, 1 file:

```diff
-    return x ? "| grep -F \"${p}+\"" : ""
+    return x ? "| grep -F \"${p}+\'' : ""
```

These still parse, and do something else.

A match in a condition, 5 places. `n` is compared, no longer set:

```diff
-    if ((n = k =~ /^switch:(\d+)$/)) {
+    if ((n == k ==~ /^switch:(\d+)$/)) {
```

A string over several lines, after another one with an escape code, 1 file. `${name}` is no longer filled in:

```diff
-    return """
+    return '''
-    """
+    '''
```

Text in strings over several lines, 217 files. Spaces at the end of a line, blank lines or the indent change. In a shell script this mostly doesn't matter, and in an expected value it can. In one more file, `import` lines inside such a string were taken out.

```diff
-    return """first   
-        
-
+    return '''first
-"""
+'''
```

groovyfmt leaves the text of such strings alone. The 3 files in its column have `'a' + 'b'` joined into one string, or `jcenter()` replaced by `mavenCentral()`, as JCenter is shut down.

## Time and memory

Each project was linted three times, and the table has the median. The machine is a Linux virtual machine with 6 aarch64 cores and 10 GB, and did nothing else. Java had 2 GB.

The smallest, the middle and the largest project are those by lines, and the slowest is the one that npm-groovy-lint with its server takes longest for.

|  | files | lines | npm-groovy-lint | with its server running | groovyfmt |
|---|---:|---:|---:|---:|---:|
| smallest | 48 | 615 | 2.57 s | 0.26 s | 4 ms |
| middle | 95 | 8,433 | 4.07 s | 0.65 s | 9 ms |
| largest | 1,086 | 120,090 | 15.57 s | 4.98 s | 83 ms |
| slowest | 544 | 102,470 | 89.72 s | 63.42 s | 88 ms |
| all | 4,571 | 606,926 | 314 s | 151 s | 0.84 s |

| Most memory | npm-groovy-lint | with its server running | groovyfmt |
|---|---:|---:|---:|
| in the smallest run | 448 MB | 550 MB | 35 MB |
| in the largest run | 2,379 MB | 2,381 MB | 109 MB |

npm-groovy-lint starts a server on its first run, which stays for later ones. The column for it has runs with that server already up and no file changed in between, so that it can use its cache: its best case. The first run with it took up to 86.94 s. The memory is of all processes together, the server's included.

## Where npm-groovy-lint is better

- It compiles the code, so it can report a class that doesn't exist, or a wrong type in code with `@CompileStatic`. groovyfmt never does. In these projects npm-groovy-lint had 554 such reports that groovyfmt lacks, and we found [none that was an error of the project](#codenarc-or-npm-groovy-lint-is-wrong).
- It runs rules written in Groovy, and reads its configuration from JavaScript and YAML too. groovyfmt runs no code of a project and reads only the JSON forms. It warns when it leaves out one of the others.
- Its fixes leave fewer reports, as the [tables above](#fixes) show. It fixes UnnecessaryToString, UnnecessaryGroovyImport, InsecureRandom and AssignmentInConditional, which groovyfmt mostly only reports.
- It has a rule, with options, for each part of the layout, and can fix one alone. groovyfmt formats in one style with few options.
- It fixes the layout of `.nf` files. groovyfmt lints them and doesn't format them.
- It reads some files with Nextflow's typed syntax (`params { input: Path }`), for which groovyfmt has a syntax error: 4 of 661 public `.nf` files ([#396](https://github.com/costajohnt/groovyfmt/issues/396)).
- It reads a source directory named `build`, which groovyfmt skips unless it is named.
- It checks the length of lines in a file that isn't valid Groovy. groovyfmt reports only the syntax error there.
- It reports each name in a declaration such as `int m, n`. groovyfmt's UnusedVariable misses some when the declaration has a type ([#426](https://github.com/costajohnt/groovyfmt/issues/426)).
- Its CodeNarc has 402 rules, some of them not in npm-groovy-lint's own list of 390. groovyfmt has nothing for 10 of these:
  - 5 need the compiled classes of the code: ClassNotSerializable, CpsCallFromNonCpsMethod, ExpressionInCpsMethodNotSerializable, ForbiddenCallInCpsMethod, ParameterOrReturnTypeNotSerializable
  - 1 needs a report on test coverage: CrapMetric
  - 2 are on the spaces around `//` and `/*`: SpaceAfterCommentDelimiter, SpaceBeforeCommentDelimiter
  - 2 have no equivalent yet: ClosureInGString, NoScriptBindings

groovyfmt has 413 rules, its own included. A rule of the same name can differ in what it reports, as [above](#left-out-or-added-on-purpose). One that needs the type of an expression from another file or a library can't be exact in groovyfmt, and reports less.

## How this was made

[scripts/compare-npm-groovy-lint.py](../scripts/compare-npm-groovy-lint.py) made every number in the tables. It says how to run it.

- The projects are public ones with a `.groovylintrc.json`. They aren't a random sample.
- Every report that only one tool has was put into a group by a pattern written after reading reports of that kind. The groups are a judgement, and somebody else may draw the line between "on purpose" and "wrong" elsewhere.
- npm-groovy-lint ran without network, with `@Grab` turned off (`-Dgroovy.grape.enable=false`) and with 2 GB of memory for Java. With `@Grab` on, CodeNarc failed on a file that uses it and npm-groovy-lint showed neither reports nor an error, so the setting is in npm-groovy-lint's favour.
- "Still parses" means that Groovy reads the file. Nothing was compiled or run, so a fix that changes what a program does is only found where a string changed.

## The repositories

- [aboe026/jenkins-shared-library](https://github.com/aboe026/jenkins-shared-library/tree/a9f0b5f07598d9053d0e00cb37917f8cfe69d213)
- [adoptium/ci-jenkins-pipelines](https://github.com/adoptium/ci-jenkins-pipelines/tree/975164479dd8b377d7a2f084d28fee77e3acc7fe)
- [bio-raum/gabi](https://github.com/bio-raum/gabi/tree/5725f977e2356d279fd5593ede680a90a5575c7d)
- [chrisred/logicmonitor-zerto](https://github.com/chrisred/logicmonitor-zerto/tree/11f0ebe3b62c53ef2f216e940e5ecf51735c1f54)
- [CodeNarc/CodeNarc](https://github.com/CodeNarc/CodeNarc/tree/3798c50332d1cceb237462dec79d52f9dfdb6f5f)
- [couchbase/sync_gateway](https://github.com/couchbase/sync_gateway/tree/2a85702677f7017a4703daf41e8775d2ce66cee5)
- [crazyrokr/callis-java](https://github.com/crazyrokr/callis-java/tree/745299bafa21241ae42b4c76f97a9b0239aa5dc8)
- [csramanareddy/jenkins-pipeline-scripts](https://github.com/csramanareddy/jenkins-pipeline-scripts/tree/301e47f5ba3c1df3d8369e52c47b44e53fe80e5d)
- [DontShaveTheYak/jenkins-std-lib](https://github.com/DontShaveTheYak/jenkins-std-lib/tree/c9049318b8fafaee3db3151add11e42b5a0a7b21)
- [ericmaino/gradle-lifecycle](https://github.com/ericmaino/gradle-lifecycle/tree/1b839ad5ceff894c78225ca81e4f4684294ac118)
- [folio-org/pipelines-shared-library](https://github.com/folio-org/pipelines-shared-library/tree/3bc50f40461088e7a364efed5f2439011b18cdb1)
- [JPTeamIOR/nf-PCAProfiler](https://github.com/JPTeamIOR/nf-PCAProfiler/tree/f0db6b23cd2ad330a3d774c81ff1d1858bc494b8)
- [LFDT-Paladin/paladin](https://github.com/LFDT-Paladin/paladin/tree/67b3c0cf35193a4baa56995d4d843f531d35beb9)
- [ljbotero/hubitat-flair-vents](https://github.com/ljbotero/hubitat-flair-vents/tree/a2287cbf2c2bbf52e2b846f60d1679befdd6eed8)
- [MauroDataMapper/mauro-micronaut](https://github.com/MauroDataMapper/mauro-micronaut/tree/3a67c631e9510851e1564ab1b170b65e0499c107)
- [mschuchard/jenkins-devops-libs](https://github.com/mschuchard/jenkins-devops-libs/tree/bb831d3f133c1858c382d686254f09ed1aad996a)
- [nextflow-io/nf-schema](https://github.com/nextflow-io/nf-schema/tree/c3986dfbf08ca076f1d27b20cd829f67edcce001)
- [nf-neuro/nf-bids](https://github.com/nf-neuro/nf-bids/tree/57e4e3134e770075ab276cf2d4e356aaa44ac43c)
- [Nomi-CEu/Nomi-CEu](https://github.com/Nomi-CEu/Nomi-CEu/tree/6da8a432bb2c9a4186de94198d07b5b15c461d64), only `overrides/groovy`
- [opencord/ci-management](https://github.com/opencord/ci-management/tree/2888211b0385d4f336a4982a989e84146b24ff52)
- [openlibraryenvironment/mod-rs](https://github.com/openlibraryenvironment/mod-rs/tree/6547cfef2139e6b3de2b16b00f3376afeb965402)
- [opensearch-project/opensearch-build-libraries](https://github.com/opensearch-project/opensearch-build-libraries/tree/9f6449b854c1623d4538fdf4a43802798f6bb832)
- [Percona-Lab/jenkins-pipelines](https://github.com/Percona-Lab/jenkins-pipelines/tree/d9628d9969a8c97e9eede79af7b474090e1ca6e1)
- [platiagro/tests](https://github.com/platiagro/tests/tree/488b5ef16e48451792bd3ca7ef3f6c5f53a9fc45), only `cucumber-geb`
- [quiltdata/nf-quilt](https://github.com/quiltdata/nf-quilt/tree/f77d10e6ee2a683d0d7899522a2b1e1da289e41a)
- [syepes/Hubitat](https://github.com/syepes/Hubitat/tree/72e8d3ef67e3920336bd4030bcec4dc0826f1b64)
- [TerryEbdon/WebDoxy](https://github.com/TerryEbdon/WebDoxy/tree/256dfd9c3d8fa437570a084c2dabf1f2341f1fe3)
