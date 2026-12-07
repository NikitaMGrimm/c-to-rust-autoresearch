# Benchmarks

The programs come from DARPA's
[TRACTOR test corpus](https://github.com/DARPA-TRACTOR-Program/PUBLIC-Test-Corpus)
at revision `37960ee08a7c644ee66e29855eca33903f702e67`, under the MIT licence in
[LICENSE-TRACTOR](LICENSE-TRACTOR). Only the development set is here. The
validation and held-out sets are in a private repository, so the research
loop never sees them. So is a transfer set from IBM's Project CodeNet, which
shows whether the loop's rules carry over to programs from another source,
and a second validation set from CodeNet, which gives a run a score on unseen
programs that TRACTOR's few validation programs are too few for.

Agent-written and hand-written programs are not part of any set for now.

## Programs

`cargo run -p bench --bin intake` converts the standalone programs of batteries
B01 and B02, from both the public tests and the formerly hidden tests:

- `gN_name.c` is TRACTOR's `main.c`, unchanged.
- `gN_name.json` names the source and lists the inputs. Each input holds the
  command-line arguments and standard input of one TRACTOR test vector; for
  a library program, the arguments are the vector's state, one per field.

A library test case becomes a program too when its family has no program
from an executable test case and TRACTOR's Rust runner does nothing but one
plain call: its state holds only numbers, `bool`s and strings, and its `run`
passes fields, or a string's first byte, to the library's function and may
store the result in a field. The program is the library's source with its header inlined and a
generated `main`, marked by a comment, that reads the state from the
command line, one argument per field, makes the call and prints the result
field. An input then also needs the expected result, with floats compared as
TRACTOR's runner does: equal within 1e-6, or within the type's machine
epsilon relative to the larger value. Since the program prints only the
result, TRACTOR must expect every other field to stay as it was.

The evaluator runs the C and the Rust program on every input. An input is kept
only if the sanitized C build gives TRACTOR's expected exit code, and its
expected standard output where the vector gives one, twice in a row. Builds
with `clang-18 -O2` and `gcc -O2` must then print the same and exit alike,
since undefined behaviour that the sanitizers miss often changes the output
of an optimised build. A MemorySanitizer build must also find no read of
uninitialised memory, which an optimised build shows only now and then.

| Not used | Count | Why |
|---|---:|---|
| Library forms of a family that has a program | 46 | They repeat its code |
| Library runners that do more than one plain call | 67 | Their state or call needs more than a generated `main` |
| Several source files | 22 | The transpiler reads one file |
| No usable input left | 6 | |
| Inputs marked as undefined behaviour | 44 | Dropped; the rest of the program stays |
| Inputs with undefined behaviour the sanitizers miss | 2 | `atoi` beyond `int`; listed in the intake tool |
| Inputs with a pattern as expected output | 48 | Dropped; the expected output cannot be checked exactly |
| Inputs in a format the intake tool does not know | 1 | Dropped |

## Difficulty groups

The intake tool assigns each program the highest group whose C features
appear in it, using Clang's syntax tree. This is a heuristic, and the
`signals` field in each JSON file records what it found.

| Group | Features detected |
|---|---|
| G5 | `union`, `goto`, function pointers, `void *` |
| G4 | `malloc`, `calloc`, `realloc`, `free`, `strdup` |
| G3 | `->`, `&`, other pointer variables |
| G2 | arrays, `char *` strings, `string.h` functions |
| G1 | everything else |

Command-line parsing does not count: `main`'s parameters, `char *` variables
in `main`, and `&` passed to `scanf` or `strtol`.

## Split

A family is a test case together with its library form, if one exists. Within
each group, families go to the development, validation and held-out sets in
the ratio 2:1:1, ordered by a secret seed. Families listed in
[inspected.txt](inspected.txt) always go to the development set, because
agents named or read them during earlier feasibility probes. Assignments are
stored and never change; later runs only assign new families. Three families
build their program with `-fno-strict-aliasing` but otherwise repeat another
family's program; each was assigned by hand to that family's set, so the twins
share a set.

| Group | Dev | Validation | Held-out |
|---|---:|---:|---:|
| G1 | 10 | 4 | 3 |
| G2 | 9 | 4 | 3 |
| G3 | 11 | 5 | 6 |
| G4 | 3 | 2 | 2 |
| G5 | 17 | 9 | 8 |
| Total | 50 | 24 | 22 |

Most library programs land in G5: libraries use `void *`, `goto` cleanup,
unions and function pointers, and a program's group is the highest feature
anywhere in its file, although its test calls one function.

The private sets, the transfer set and the second validation set included,
are fixed by their manifest,
whose SHA-256 is
`199bb8d6abd4983e7b50806f1ef06e98b5cb3f2b7bbb2633ff3dda6998c33dc5`.

TRACTOR's programs are public, so a loop agent with network access could still
find the validation and held-out programs. The loop must run without network.

## Variants

`cargo run -p bench --bin variants -- PRIVATE_DIR` makes three variants of every
program in every set, so that a rule which only memorises a program fails on
them:

- `__r`: every identifier the program declares, including macros, gets a
  made-up name, the same everywhere.
- `__k`: the renamed program with about half of its decimal constants of 2 or
  more changed by a small amount. The generated `main` of a library program
  stays as it is, since a changed argument count would make every input fail
  before the library runs.
- `__i`: the original program on inputs whose numbers are partly replaced by
  others with as many digits. For a program that calls `atoi`, `atol`,
  `atoll` or the `scanf` family, inputs with a number beyond `int` are left
  out, as with fuzzed inputs.

A variant keeps the inputs on which it passes the same C checks as the
benchmarks. Because the evaluator compares the Rust program with the C
program, a variant needs no expected output. All variants are private,
including those of development programs, so the loop agent cannot memorise
them either.

| Set | Variants | No valid constants change | No numbers in inputs |
|---|---:|---:|---:|
| Dev | 127 | 15 | 8 |
| Validation | 61 | 8 | 3 |
| Held-out | 54 | 8 | 4 |

Renamed variants kept every input of their original.

## Fuzzed inputs

TRACTOR gives most programs a few inputs, and a translation can pass all of
them while getting C's behaviour wrong elsewhere.
`cargo run -p bench --bin fuzz -- PRIVATE_DIR [SET]` changes each program's
inputs, in every set or in `SET` alone, at random: numbers become edge values such as `2147483648`, neighbours or other
digits; arguments and lines of standard input are dropped, repeated or cut
off; single characters are deleted, replaced or inserted. A candidate is kept
when it passes the same C checks as the benchmarks and the C program prints or
exits unlike on every input kept before, up to 10 per program. Programs that
call `atoi`, `atol`, `atoll` or the `scanf` family only get numbers that fit
an `int`: these functions have undefined behaviour on larger numbers, which
the sanitizers do not catch. Development programs get `NAME.fuzz.json` here;
the private sets keep theirs. The seed is fixed, so a rerun writes the same
files.

| Set | Fuzzed inputs | Programs with them | Programs |
|---|---:|---:|---:|
| Dev | 410 | 47 | 50 |
| Validation | 175 | 20 | 24 |
| Held-out | 159 | 20 | 22 |
| Transfer | 1,313 | 190 | 200 |
| Second validation | 2,017 | 288 | 300 |

The evaluator reports them as a separate result for now, so the pass rule
stays as it is. Of the four hand translations of dev programs that pass, two
fail a fuzzed input: one where `strtod` accepts an empty argument, and one
where `scanf("%d")` reads `44Z` as 44.

## Near-copies

Some TRACTOR test cases nearly repeat another under a different name, and the
split by family can put the two on different sides. A rule learned on a
development program then passes its private twin almost for free, which looks
like transfer but is not. `cargo run -p bench --bin near-copies -- PRIVATE_DIR`
compares every private program with every development program by the Jaccard
similarity of their token 4-grams, ignoring comments and the `main` that
intake generates for a library test case. A private program
counts as a near-copy from 0.5; no pair from TRACTOR scores between 0.41 and
0.53. The list stays private, and results for the private sets are reported
with and without near-copies. The gate logs both validation scores; its decision uses
all programs. `near-copies PRIVATE_DIR SET` compares one set alone and leaves
the entries of the other sets, which may be sealed, as they are.

| Set | Near-copies | Programs |
|---|---:|---:|
| Validation | 10 | 24 |
| Held-out | 4 | 22 |
| Transfer | 0 | 200 |
| Second validation | 0 | 300 |

## Transfer set

All other sets come from TRACTOR, so a rule that fits TRACTOR's style can
score well on each of them. The transfer set holds 200 programs from
[IBM's Project CodeNet](https://github.com/IBM/Project_CodeNet), solutions
that AIZU's and AtCoder's online judges accepted, under the Community Data
License Agreement - Permissive 2.0. It is private and has no development
part: no loop sees it, and the gate does not evaluate it. It is evaluated
afterwards on the commits a run kept, with
`cargo run -p eval --bin transfer -- PRIVATE_DIR RUN`, and reported apart
from the TRACTOR sets.

`cargo run -p bench --bin codenet -- CODENET_DIR PRIVATE_DIR` takes the
problems with accepted C solutions whose sample input and output CodeNet
verified, and merges problems that CodeNet lists as identical into one
family. Families come in an order derived from the secret seed, and each
family's program is the first of at most 10 of its accepted C solutions, in
such an order, that passes the same C checks as the benchmarks on the
sample input and prints CodeNet's expected output as a judge compares it,
without trailing spaces and blank lines. Source and input must be UTF-8, and
a program that calls `atoi`, `atol`, `atoll` or the `scanf` family gets no
input with a number beyond `int`. Groups come from the intake tool's feature
detection, the fuzz tool adds inputs to the sample, and `near-copies`
compares the set with the development programs as well.
`PRIVATE_DIR/codenet.json` records each program's source and why every other
solution tried was left out.

| Group | Programs |
|---|---:|
| G1 | 31 |
| G2 | 98 |
| G3 | 24 |
| G4 | 21 |
| G5 | 26 |
| Total | 200 |

128 programs come from AIZU and 72 from AtCoder. They took 207 of CodeNet's
2,864 families with a verified sample, in seeded order:

| Left out | Count |
|---|---:|
| Solutions that do not build with the default C flags | 47 |
| Solutions whose output differs from CodeNet's expected output | 22 |
| Solutions with a sanitizer error on the sample | 13 |
| Solutions that read uninitialised memory | 3 |
| Solutions that parse a number beyond `int` | 2 |
| Families without a program in 10 solutions | 7 |

## Second validation set

The validation set has 24 programs, 14 of them no near-copies. One program is
4 points of its score, and the score stands still over most of a run. The
second validation set, `validation-codenet`, holds 300 programs from the
families of Project CodeNet that follow those of the transfer set:

```sh
cargo run -p bench --bin codenet -- CODENET_DIR PRIVATE_DIR --validation
```

The families are in the same seeded order and a family's program is chosen
by the same rule as for the transfer set. The tool skips as many families as
`PRIVATE_DIR/codenet.json` says the transfer set tried, so a family is in one
of the two sets at most, and it stops where that file counts other families
than the archive has. It writes `PRIVATE_DIR/validation-codenet` and
`PRIVATE_DIR/validation-codenet.json` and leaves the transfer set as it is.

| Group | Programs |
|---|---:|
| G1 | 54 |
| G2 | 140 |
| G3 | 27 |
| G4 | 21 |
| G5 | 58 |
| Total | 300 |

178 programs come from AIZU and 122 from AtCoder. They took the 312 families
after the transfer set's 207:

| Left out | Count |
|---|---:|
| Solutions that do not build with the default C flags | 65 |
| Solutions whose output differs from CodeNet's expected output | 25 |
| Solutions with a sanitizer error on the sample | 21 |
| Solutions that read uninitialised memory | 5 |
| Solutions where an optimised build disagrees with the sanitized one | 1 |
| Solutions that parse a number beyond `int` | 1 |
| Families without a program in 10 solutions | 12 |

No program nearly repeats a development program, and none a program of the
practice pool that the run's driver had read by then. The
reference checks are those of the evaluator at the time of the build, a
month after the transfer set's.

The set has no development part and no loop reads its programs. Where the
private directory has the set, the gate evaluates it at every judging and
rejects a commit with which one of its programs turns newly wrong, as on the
other private sets. Its pass count decides nothing: a commit is not rejected
for lowering it. The gate's log holds
the number of the set's programs in each stage and no name.
`transfer --set validation-codenet` evaluates the set on the commits a run
kept, which gives its history for a run from before the gate evaluated it.
While work on the transpiler goes on only the number of programs in each
stage is read from either result, since a program's name or its refusal
would say what to build next. Programs of the transfer set's source are
thereby scored during a run; the transfer set itself stays sealed until the
end.

## Practice set from CodeNet

The transfer set and the second validation set are never read, so they
cannot say which rule is missing. A practice set of CodeNet programs that a
driver may read does: the transpiler's refusals are counted by kind on it,
and a change is scored on it before its judging. It is no benchmark set. No
gate evaluates it and it is not in this repository.

```sh
cargo run -p bench --bin codenet -- CODENET_DIR PRIVATE_DIR --practice OUT_DIR [--after EARLIER_DIR]...
cargo run -p bench --bin near-copies -- PRIVATE_DIR --pool OUT_DIR
```

The first command takes the families after those that both private sets
tried, in the same seeded order and by the same rule, so a family of the
archive that the private sets were taken from is in one of the sets at
most. That holds for the archive's list of identical problems as it was
then: the tool sees that a private program's own problem has moved to
another family, but not that another problem of its family has. It checks
both sets' reports against that order and stops where one does not fit; it
takes the reports as the tool wrote them and cannot tell one that was
written by hand to fit. It writes the programs and their report,
`codenet-practice.json`, to `OUT_DIR`, which must not exist and must lie
outside the private directory, and writes nothing to the private directory.
The second command deletes the programs that nearly repeat a private
program and takes them out of the report, so that nothing says which they
were; it needs the sealed sets open and prints two counts. It stops before
it deletes anything when the report is a link, which could lead to a report
of the private directory. Nobody reads `OUT_DIR` before it has ended
without an error; after an error it is run again.

The tool also stops when an earlier set's report counts more families than
the archive has or names a program after another family than the archive
now puts its problem in, and when a private set's report does not hold the
set's whole size with a family of its own for each program.

600 programs came from the 639 families after the 519 of the private sets;
40 of them nearly repeat a private program and were deleted, so the set
holds 560. 1,706 of CodeNet's 2,864 families with a verified sample were
never tried. This set was built before `near-copies` took the deleted
programs out of the report itself; a separate step did the same then.

| Left out | Count |
|---|---:|
| Solutions that do not build with the default C flags | 174 |
| Solutions whose output differs from CodeNet's expected output | 49 |
| Solutions with a sanitizer error on the sample | 47 |
| Solutions that parse a number beyond `int` | 44 |
| Solutions that read uninitialised memory | 5 |
| Solutions that do not run the same twice | 1 |
| Solutions over the time limit | 1 |
| Families without a program in 10 solutions | 39 |

From this set on, a driver has read programs of the source of the second
validation set and the transfer set. Their programs stay unseen; their
source does not. A run's results on them are reported as before or after
the practice set was read.

A later practice set comes from the families after those of the earlier
ones. Each `--after EARLIER_DIR` names the directory of an earlier practice
set, in the order the sets were built; the new set starts after the families
that both private sets tried and then those that each earlier practice set
tried. An `EARLIER_DIR` must lie outside the private directory and its
report must be a plain file of its own, not a link, which could lead to a
report of the private directory. `OUT_DIR` and the scratch directory must
not lie in an `EARLIER_DIR`, which a driver may read already. The tool
checks these paths first and uses them afterwards, and nothing stops
another process from replacing a directory or a report in between: run it
while no agent, gate or replay runs. The private sets' reports are checked
as above. An earlier practice set's report has
lost its near-copies of private programs, maybe the program of the last
family it tried, so it is checked only for what it still says: it counts the
archive's families, it starts where the set before it stopped, it tried at
least one family, the families it tried fit into the archive, each program
it lists is of one of those families, and the archive still puts the
program's problem into that family. It need not hold its whole size or list
its last family. When the reports are the tool's own and are given in the
order the sets were built, the sets share no family. A wrong count there
cannot reach a private set: one that is too small makes the new set share
families with an earlier practice set, which may be read anyway, and one
that is too large skips families that no set used, or leaves too few
families for the new set, so that the tool stops. `near-copies --pool`
cleans the new set against the private sets before anyone reads it.

## Practice pool

The development set is small, and a driver that has passed most of it has
little left to steer by. A practice pool gives it more programs to read and
to list refusals of: single-file C programs from a public source that is
neither TRACTOR nor CodeNet. The pool is no benchmark set. No gate evaluates
it, no result is reported on it, and it is not in this repository, since its
sources have licences of their own.

`loop/cargo run -p bench --bin pool -- TAG SOURCE_DIR POOL_DIR` copies each
C file under `SOURCE_DIR` to `POOL_DIR/gN_TAG_PATH.c` when it is a program
that runs without arguments and input and that run passes the same C checks
as the benchmarks. `PATH` is the file's path in the source, and the group
comes from the intake tool's feature detection. Before anything of a
program runs, its object files, built as the reference builds them, may
need no symbol beside a fixed list of the C library's, which reach only
memory, standard input and the standard streams, and its text may not name
assembly, nor may an object file define a symbol that configures a
sanitizer. That leaves out the library's functions for the network, other
processes, files and the terminal, and those for the clock and `getenv`
too, so that a run repeats. It is a filter for sources that were not
written against it, not a sandbox: assembly behind pasted tokens, an
instruction from a compiler's intrinsic, such as a read of the processor's
time stamp, and `main`'s third parameter pass it. The
evaluator runs C programs without a sandbox, so take a pool only from a
source that you would run so. The collection itself runs through
`loop/cargo`, with both directories in the checkout.

`cargo run -p bench --bin near-copies -- PRIVATE_DIR --pool POOL_DIR` then
deletes the pool's programs that are near-copies of a validation, held-out
or transfer program or of one of the second validation set, and those that
have the name of a private program or variant. It prints how many, also where it fails, and writes nothing to
`PRIVATE_DIR`; the pool must lie outside it. A private set that is made
after a driver has read the pool cannot be kept out of it that way:
`near-copies PRIVATE_DIR SET --read POOL_DIR` deletes nothing and writes the
programs of `SET` that nearly repeat a pool program to
`PRIVATE_DIR/near-copies-pool.json`, so that the set's results can be given
without them. A driver gets the pool only
after this.

## Generated programs

Wrong translations have mostly turned up where constructs meet: a pointer
field moved out and read again, a `free` in a branch before a later use,
pointer arithmetic beside indexing, a `goto` into a block. The TRACTOR sets
hold few such combinations.
`cargo run -p bench --bin generate -- PRIVATE_DIR [--count N] [--jobs N]`
writes N small C programs, 300 by default, to `PRIVATE_DIR/generated` as
`gen_NNNN.c` with a spec `gen_NNNN.json`. The set is private and no agent may
read it. Everything is derived from the secret seed: candidate `i` depends
only on the seed and `i`, and the set is the first N candidates that pass, so
a rerun writes the same files and a larger N keeps a smaller set as its
prefix.

A program is 15 to 80 lines of C99 using only `stdio.h`, `stdlib.h` and
`string.h`. It reads one to three numbers with `scanf`, returns 1 when one is
missing and 2 when one is outside -999..999, and prints its state along the
way and at the end. It combines two to five of nine families of constructs
that share variables: integer expressions mixing widths and signedness;
`if`, loops, `switch` with fall-through, `break` and `continue`; local and
2-D arrays with in-place algorithms; pointers to scalars and into arrays,
including pointer walks, differences and a pointer to a pointer; structs by
value, by pointer, nested, in arrays and holding arrays; heap buffers with
`realloc` and frees on one path, and linked lists with nodes moved, split,
joined, popped and freed; helpers with recursion, a function pointer, a
static local and a global; string buffers; and `goto` to a cleanup label,
out of nested loops, backward as a loop and into a block.

A tenth family gives most programs pointers that share an object where a
translation would move ownership: a pointer field copied into a local
without clearing it and both read, in the same block, after it, in the next
round of a loop or inside a function; the same objects reached as
`a[i]->p`, `a[i].p`, `(&s)->p` or `(*s).p`, through tables of records that
hold a pointer and a record that holds a heap array; a pointer handed to a
function chosen by a condition, and an owner that a function frees only on
some condition and reports by its return value; lists changed through a
pointer to a pointer; paths through two and three links; pointers into the
middle of an array and one past its end as arguments; and owners swapped,
rotated or moved to another container, or a buffer grown while an index
into it is kept. About a third of the programs are such a shape and little
else, since a translator that refuses one construct refuses the whole
program. Integer shapes join them: compound assignment to a narrower type,
comparisons after implicit conversion, shifts of promoted values, `/` and
`%` by negative numbers, products that wrap in 32 bits beside 64,
post-increment in an index, side effects in the right operand of `&&` and
`||`, chained assignment and unsigned counters that count down to zero.

Each program gets four inputs, such as zeros, small positives, negatives and
numbers near the bounds. The generator keeps a range for every integer, the
targets of every pointer and whether heap memory is live, so a program is
free of undefined behaviour and leaks on every input in range by
construction: arithmetic that could overflow is reduced with `%` or done in
unsigned or wider types, indices stay in range, and memory is freed exactly
once. A program is kept when it passes the same C checks as the benchmarks
on at least two of its inputs that print differently, with only those
inputs. The tool prints counts only.

The gate evaluates the set where the private directory has it. Its passes
are logged and decide nothing; a candidate with which one of its programs
newly runs wrong or newly does not compile is rejected, as on the other sets.

## Regenerating

```sh
cargo run -p bench --bin intake -- ~/.cache/c-to-rust-autoresearch/tractor ../c-to-rust-autoresearch-holdout
```

The first argument is where the corpus is fetched. Keep it outside this
repository, because it contains the validation and held-out programs too. The
second argument is a checkout of the private repository. Run `variants` after
`intake`, then `fuzz` (`intake` removes the fuzzed inputs; `fuzz PRIVATE_DIR
SET` fuzzes one set and leaves the others closed), then update the
manifest as the private README describes, and run `near-copies` whenever a set
changes. `generate` needs only the seed and can run at any time. The transfer set comes from an unpacked
[Project_CodeNet.tar.gz](https://codait-cos-dax.s3.us.cloud-object-storage.appdomain.cloud/dax-project-codenet/1.0.0/Project_CodeNet.tar.gz),
also kept outside this repository, since it contains the transfer programs:

```sh
cargo run -p bench --bin codenet -- ~/.cache/c-to-rust-autoresearch/codenet/Project_CodeNet ../c-to-rust-autoresearch-holdout
```

Run it before `fuzz`, which gives its programs fuzzed inputs too. The second
validation set comes from the same archive, after the transfer set, with
`--validation`.
