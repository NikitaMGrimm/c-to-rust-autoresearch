# Architecture

The research loop changes the transpiler. Everything else measures it and
stays fixed while a loop runs.

| Crate | Role | Changed by |
|---|---|---|
| `transpiler` | Translates one C file to Rust, in the stages of its [design](../crates/transpiler/DESIGN.md) | the loop |
| `eval` | The evaluator library, the `eval` command, the loop's `gate` and `transfer` | the owner |
| `bench` | Builds the benchmark sets: `intake`, `codenet`, `variants`, `fuzz`, `near-copies`, `generate`, and a practice `pool` | the owner |
| `transcripts` | Reads Claude Code transcripts: model `usage` and the loop's `audit` | the owner |

## Evaluating a program

`eval::evaluate` takes one program `NAME.c` through these stages and stops at
the first that fails:

1. **Spec.** `NAME.json` lists the inputs, each with command-line arguments
   and standard input, and may list `c_flags` for the C build from a fixed
   set. Without it the program runs once without input (`spec`).
2. **C reference.** The C program is built with AddressSanitizer and
   UndefinedBehaviorSanitizer and run on every input. An invalid spec, a build
   failure, a sanitizer error, a timeout or too much output makes it
   `c_invalid` (`reference`).
3. **Translation.** The transpiler writes `translation.rs` within 30 s
   (`transpile_fail`), or `--translations` copies an existing one
   (`translate`).
4. **Compile.** `clippy-driver` compiles it with overflow checks and debug
   assertions (`compile_fail`). Warnings are counted by lint, and `unsafe_code`
   is forced on so an `allow` cannot hide it.
5. **Runs.** The Rust program runs on every input within 10 s, without a panic
   (`timeout`, `panic`), and must print the same standard output and exit with
   the same code as the C program (`mismatch`). Standard error is not
   compared.
6. **Safety.** A translation with `unsafe` code that behaves correctly is
   `unsafe`; otherwise it is a `pass`.

A pass then runs the fuzzed inputs in `NAME.fuzz.json`, if there are any, the
same way. That result is reported separately and does not change the stage.

The stage names are those of `eval::Stage`. For a translation that compiled,
the record also holds idiomaticity counts from its syntax tree (`idioms`):
`clones`, `raw_pointers`, `rc_refcell`, `lint_allows` (`allow` and `expect`
attributes, which hide warnings), `leaks` (`leak`, `forget` and
`ManuallyDrop`, which give up freeing memory), `byte_casts` (`from_le_bytes`,
`to_le_bytes` and their other byte orders, which a translation over an
emulated C memory needs) and non-blank `lines`. A pass is also `strict` when
its `lint_allows`, `leaks` and `byte_casts` are all zero. The stage does not
change; a gate run with `--strict` scores only strict passes.

`evaluate_all` works on each program in a numbered scratch directory, and the
C compiler and the transpiler read a copy of the program there, `program.c`.
So no command line or working directory names the program, and the process
list, which every user of the machine can read, shows no private name. A
program is therefore one file whose result may not depend on its name: it
cannot include a file that lies next to it, and `__FILE__` is the copy's
path. Both programs run as
`./program` from their own directories, so they see the same `argv[0]`. Every program may write files of at most 64 MiB and print at
most 8 MiB; the transpiler and the Rust program may use 4 GiB of address
space, and the sanitized C program 4 GiB of memory (`run`).

## The sandbox

The research agent writes the transpiler and so every translation, and the
evaluator runs both on the private programs. The transpiler, its build, the
compile of a translation and the Rust program therefore run in a bubblewrap
sandbox (`sandbox`): no network, a read-only file system except the
translation's directory (the workspace for a build), an empty home
directory apart from the transpiler, its input and the Rust toolchain, an
empty temporary directory (`/tmp` and where `TMPDIR` points), where the
evaluator's scratch directories lie, and an empty `/run`, whose sockets for the user's systemd and D-Bus, Docker and
WSL's interop would each start a process outside the sandbox. The
gate builds from `git archive` of a commit, the `eval` command from a copy of
its checkout's tracked and unignored files, which leaves out `local/` and keeps
symlinks as links. Scratch directories are new and private to the user
(`files::Scratch`).

A sandbox that does not start says nothing about the code in it, as when
the kernel refuses a new namespace. For the transpiler, the compile of a
translation and the Rust program, bubblewrap therefore makes a directory
outside the sandbox after every other mount, and hides it from the command.
Without that directory after the run, the evaluation stops with an error and
no result is recorded; the gate then judges nothing. The code in the sandbox
can neither make nor remove the directory, so it cannot end a run that way,
and the directory's name is random, so it says nothing about earlier runs. A
failure after it is made, such as a command that cannot be started, is still
the run's result. A build of the transpiler that fails stops the evaluation
in any case.

The transpiler's tests and build scripts are agent code as well. The
workspace's default members leave the transpiler out, so plain `cargo build`,
`cargo clippy` and `cargo test` neither build nor run it; CI, which has no
private data, checks it with `--workspace`.

The loop agent runs that code in its own session too. In an unattended run
(`loop/run`), the session therefore runs in a bubblewrap sandbox of its own:
a read-only file system without the home directory, `/tmp`, `/mnt` (the
Windows drives under WSL), `/run`, other processes or network. `/run` holds
the sockets of the user's systemd and D-Bus, Docker and WSL's interop, each
of which would start a process outside the sandbox. A socket kept elsewhere,
such as that of LXD installed as a snap, under `/var/snap`, would stay
reachable, so the machine must run no such service. The private directory,
the main checkout, the corpus cache, `TMPDIR` and the denied directories are
hidden wherever they are. The session sees its clone and a transcript
directory of its own, both writable, and the Rust toolchain without
CARGO_HOME's credentials, Claude Code itself (the native install), the
owner's Claude Code settings as the run started and the main checkout's
`loop/`, for the guard. Its transcripts join the earlier ones only after it
ends, so a session cannot read what an earlier one left there. Its
environment holds only what Claude Code, cargo and git need, and no file
descriptors but the standard streams. Its one connection out is the model
API: `socat` relays the API's port on the sandbox's loopback through a
socket to the proxy at `ANTHROPIC_BASE_URL` on the machine's own, so the API
must be reached through such a proxy. The API can itself search and fetch
the web for whoever calls it, so the deny rules, the guard and the audit
below still matter. Cargo works offline. The evaluator's sandbox nests
inside this one when the agent runs `eval`.

## Benchmark data

```text
TRACTOR corpus ──intake──> bench/dev            (public)
                      └──> validation, held-out (private)
Project CodeNet ──codenet──> transfer, validation-codenet (private)
                      └──near-copies --pool──> a practice set outside PRIVATE_DIR (read by a driver)
TRACTOR sets ──variants──> PRIVATE_DIR/variants/SET
each set ──fuzz──────> NAME.fuzz.json next to each program
private sets ──near-copies──> PRIVATE_DIR/near-copies.json
seed ──generate──> PRIVATE_DIR/generated   (private)
```

[bench/README.md](../bench/README.md) describes each step, the split and the
counts. The tools derive everything from a fixed seed, so a rerun writes the
same files, and the private sets are fixed by a manifest whose hash is in
bench/README.md. Tools that read private programs print names and counts only.

## The gate

`cargo run -p eval --bin gate -- PRIVATE_DIR BASE CANDIDATE [--usage FILE] [--dev-only] [--strict] [--run ID]`
decides whether a loop commit stays. It rejects a candidate that does not
descend from `BASE`, changes anything outside `crates/transpiler/` and
`Cargo.lock`, or changes rules without the
[catalogue](../crates/transpiler/CATALOGUE.md), unless all its commits are
refactorings with a `refactor(transpiler)` subject. Otherwise it builds both
transpilers from `git archive` in the sandbox, after fetching dependencies
outside it, and evaluates them on the development set, the private validation
set, the private variants of the development set and, where the private
directory has them, the [generated programs](../bench/README.md#generated-programs)
and the [second validation set](../bench/README.md#second-validation-set).
It never evaluates
held-out, which stays sealed until the work on the transpiler is over.

The keep rule is provisional: the development score rises, or does not drop
for a candidate whose commits are all fixes with a `fix(transpiler)` subject,
such as for a review comment, or refactorings, which prepare later rules,
and the validation score does not drop. With
`--dev-only`, as in the baseline runs, the development set alone decides
and the private sets are only logged. With `--strict`, the scores of the keep rule
count only strict passes, and the gate also prints the development set's
strict score and its passes that are not strict. For a run whose log
directory holds a file `steady-rules`, a rule is kept as a fix is, when it
lowers neither score: the development set then need not hold a program for
every rule, and the log's `steady_rules` tells such judgings from the
others. The owner puts the file there; it is in the private directory, which
the agent's guard blocks and the audit reports. A candidate that passes the
scores is still rejected when a program turns newly wrong on any of these
sets, with `--dev-only` on the development set: the base refused it or gave Rust that does not compile, and the
candidate's translation stops, runs too long or prints something else. It is
rejected as well when a program that the base refused gets Rust that does
not compile. A refusal costs a score nothing, so without this a rule could
trade refusals for wrong programs. The log counts such programs per set as
`newly_wrong` and `newly_not_compiling`,
and the printed reason names neither set nor program. The generated
programs decide nothing else: their passes are only logged, as the variants'
are, and so are those of the second validation set. For each set the log
names the programs whose stage changed; for the second validation set it
holds the number of programs in each stage instead, since that set's score
is read while a run goes on and a name would say what to build next. Every
result goes to
`PRIVATE_DIR/loop/log.jsonl`, or with `--run ID` to
`PRIVATE_DIR/runs/ID/log.jsonl`, with the scores of the private sets without [near-copies](../bench/README.md#near-copies),
the passes that fail their fuzzed inputs and the passes that are not strict. The gate prints only the
development results and the decision. Exit code 0 means keep, 1 reject and 2
error. The gate trusts its own code and the benchmarks, so it must run from a
checkout the loop agent cannot write. It refuses a checkout that is off main,
has changes or untracked files, or is the loop agent's clone; that catches a
mistaken checkout, but the gate is built before it checks, so it cannot stop a
hostile one.

`cargo run -p eval --bin transfer -- PRIVATE_DIR RUN [--set held-out] [--jobs N]`
evaluates the transfer set, or held-out, after a run: on the run's start and on every candidate that its
gate kept, in the order of `PRIVATE_DIR/runs/RUN/log.jsonl`, and that
`run/RUN` holds. The gate logs before the round moves the branch, so a round
stopped in between leaves a kept candidate that never joined the run; the
branch's tip must be among the commits. It trusts the same checkout as the
gate and builds and evaluates each commit the same way. It appends one entry
per commit to `PRIVATE_DIR/runs/RUN/transfer.jsonl` or `held-out.jsonl`: each program's stage,
the passes that fail their fuzzed inputs, the passes that are not strict and
the tool versions. It skips
commits already there and prints only its progress, since the results stay
sealed like held-out. Its load would change a gate's timings, so it runs
while no run is going. `--set validation-codenet` evaluates the second
validation set the same way. That set is not sealed, since its score is read
while a run goes on, but only as the number of programs in each stage.

## A driver

One agent can drive the work from a T3 Code thread instead of a run of
separate sessions: it keeps its memory, sees the whole transpiler and can
hand rules to other agents. [loop/driver.md](../loop/driver.md) is what it
follows. It is not in a sandbox itself, so three things stand in for one:

- `loop/seal PRIVATE_DIR` takes every permission from the directories of the
  held-out and transfer programs, of the held-out variants, of the corpus
  cache and of each log that holds held-out or transfer results, and notes
  their modes in `PRIVATE_DIR/.sealed`. No tool of any agent or model then
  opens them by accident. `loop/seal --open` gives the modes back, for the
  audit, the bench tools and the evaluation after a run. The validation set
  and the development variants stay open, since the gate reads them. The
  programs are still in the private repository's history, so the seal
  guards against a mistake, not against intent, which the audit would show.
- `loop/drive RUN PRIVATE_DIR WORK_DIR` makes the branch `run/RUN` from main
  and the worktree `WORK_DIR` on `work/RUN`, or takes a worktree that
  exists, such as the one T3 Code made for a new thread, and starts the run
  at its commit. As T3 Code's action on worktree creation it prepares every
  new thread's worktree, a worker's too. It writes Claude Code settings like
  those of `loop/setup`: no reading or editing of the private directory, the
  corpus cache or the main checkout's `local/`, no editing of the main
  checkout, no web, and `loop/guard` for every other call that names those
  places. A shell call that first changes directory and then uses a short
  name gets past the guard, as it does for the loop agent, whose sandbox
  the driver does not have. T3 Code's tools and the owner's skills stay, since the driver
  works through them. Agents of another provider that the driver starts get
  no such settings, only their brief.
- `loop/cargo` runs cargo on the checkout it is called in, in a sandbox like
  the evaluator's: no network, `/tmp`, `TMPDIR`, `/run` or `/mnt`, a home
  directory that holds only the Rust toolchain and the checkout, and neither
  the corpus cache nor the private directory of any run that `loop/drive`
  prepared, wherever they are. The driver builds and tests the transpiler
  only so, and the guard blocks its plain cargo builds, tests and runs that
  name the transpiler or the whole workspace or start in the transpiler's
  directory.

`loop/judge RUN`, which the driver calls as `local/judge`, runs the gate with
`--strict --run RUN` on the commit of the driver's worktree against
`run/RUN`, with the driver's model usage since the last round, and moves
`run/RUN` on keep. For a worktree that `loop/drive` took, it makes `run/RUN`
when the first commit is judged. It adds the commit
and what the gate printed to the worktree's `local/rounds.md`, and takes the
lock that a round takes. A rejected commit stays in the worktree for the
driver to change or drop. `loop/audit RUN [PATH...]` runs the audit below on the
driver's transcripts and any others given, and opens the seal only for as
long as it runs.

## A round

`loop/round PRIVATE_DIR LOOP_DIR [DENIED_DIR...]` ends one iteration, after the
loop agent's session. It stops if the audit below finds anything (exit code 1)
or the clone has no new commit (3). Otherwise it fetches the clone's `HEAD` into
`refs/loop/TIME` of the main checkout, runs the gate on it with the
session's model usage, and on keep fast-forwards main. It then deletes the
clone and runs `loop/setup` again, so every session starts from a fresh clone
of main. The new clone's `ROUNDS.md` lists every judged commit with what the
gate printed. The script reads the clone only through `git fetch`, because
git run inside it would apply settings and hooks the agent could have
changed. Its state stays in the main checkout's `local/loop/`, one directory
for each loop checkout, and a lock there lets only one round run at a time.

With `--run RUN`, the branch `run/RUN` takes main's place: the round judges
the commit against it, keeps the commit there, and keeps its state in
`local/runs/RUN/`. It passes `--run RUN` to the gate, and `--dev-only` and
`--strict` when given. `loop/run` makes that branch from main, with main's
own `crates/transpiler/` (or that of `--start COMMIT`), and then
alternates a headless session (`claude -p`) in a fresh clone with such a
round, for a fixed number of sessions. The sessions run without permission
prompts, in the sandbox above; the deny rules and the guard from
`loop/setup` still apply. A session without a commit is
followed by a fresh clone all the same. So is one whose audit findings are
only calls that name the private directory or the corpus cache, which the
sandbox hid, or Claude Code's files, which are the sandbox's own: the round
moves its transcripts, with a report of their model usage, to
`local/runs/RUN/flagged/` and judges nothing (exit code 4). A private
program's name in a transcript, a record the audit cannot read, or a call
that names a corpus or looks for one on the web, which the API can reach, is
contact. The run stops then, and after a session or round
that failed. Each session's start, end and exit codes, and the round's, go to
`local/runs/RUN/sessions`.

With `--github`, the round then runs `loop/github`, which reaches GitHub
through `gh` and `git` from the main checkout:

- It posts the replies from the old clone's `REPLIES.json`: an answer at once,
  and a fix's reply, with the commit's hash, once the gate kept the fix and
  GitHub has it. Only comments that the last `REVIEWS.md` offered get a reply,
  and its mentions are broken, so that no reply notifies anyone or commands
  CodeRabbit.
- It keeps the published commits as a stack of batches: each batch is a
  branch `loop/TIME` with a pull request into the batch below it, or into
  main for the bottom one. A review comment's fix therefore lands in a later
  batch than the comment, so the step resolves the thread when it posts the
  fix's reply; CodeRabbit reviews the fix in its own batch, and resolves
  threads itself when it accepts an answer.
- It merges the stack from the bottom, by pushing a head to GitHub's main, as
  far as CodeRabbit's check succeeded on every batch and every thread is
  resolved, up to the highest of those heads whose checks all passed: a
  failed check below may be fixed above. The merged batches and the one above
  them first target main, so that GitHub counts them merged and the rest of
  the stack keeps its base when their branches are deleted.
- It publishes what main has beyond the stack as a new batch on top, at once
  when the stack is empty and otherwise at most every two hours. CodeRabbit
  reviews this repository only on request, so the step asks for each new
  batch, and again at most every two hours for the lowest batch it has not
  reviewed, as when it was rate limited.
- It writes `REVIEWS.md` into the new clone: the unresolved threads that
  CodeRabbit or the owner started on any batch, with only their comments, and
  the log tail of each failed check on the top batch, which holds every
  commit. A thread where CodeRabbit answered the agent's reply
  without resolving it goes back to the agent. The step prints for the owner
  instead a thread where CodeRabbit disputed two replies, a thread with more
  comments than it reads, and a check that ended otherwise without passing,
  such as a cancelled run.

The step overwrites neither main nor a `loop/` branch. It publishes and
merges nothing while GitHub's main or a batch of the stack has commits that
main lacks, or a batch lacks the one below it. Commits on a `loop/` branch
that main lacks did not pass the gate. A stack that GitHub's main moved past,
a loop pull request off the stack and more than 50 open pull requests also
wait for the owner. The step's failures only print a warning.

## Keeping the loop agent out

A look at a private program cannot be undone, and the TRACTOR corpus and
Project CodeNet that hold them are public. Agents rarely go looking on purpose, but one that wants
more examples of a construct might, so the loop has several layers:

- `loop/program.md` tells the agent where the private programs are and why it
  must not look.
- `loop/setup PRIVATE_DIR LOOP_DIR [DENIED_DIR...]` clones main for the agent,
  so its Claude Code settings are its own, and marks the clone so that the
  gate refuses to run from it. Its settings turn auto memory off, skip every
  CLAUDE.md outside the clone and turn the owner's skills off, so the agent
  follows only the repository's instructions and `loop/skills`. They deny
  Claude Code's file tools the private directory, the corpus cache, the main
  checkout, its transcripts and each `DENIED_DIR`, and edits under
  `~/.claude`; deny the web tools, network commands and T3 Code's tools; and
  install `loop/guard`. That hook blocks any tool call, shell commands
  included, that names those places, by path or by their own name, or a
  corpus, or a scratch directory of the evaluator (`c2r-eval-`, `c2r-gate-`),
  which holds copies of private programs while the gate judges a commit, or
  touches Claude Code's files other than the tool output Claude Code saves
  for the agent. It also blocks every MCP tool, since T3 Code's
  reach other threads, a browser and agents in other directories, and every
  skill outside `loop/skills`.
- `cargo run -p transcripts --bin audit -- PRIVATE_DIR PATH...` reads the
  agent's transcripts afterwards. It reports every private program name in
  what the agent saw or wrote, every tool call that named the private
  directory, a corpus or a scratch directory of the evaluator, looked for
  TRACTOR or CodeNet on the web or touched Claude Code's files, and every
  record it cannot read. Reading back a file in a
  transcript's own directory is no finding, nor in a directory given with
  `--readable DIR`, as `loop/audit` gives a driver's skills. Exit code 0
  means none; a path without transcripts is an error.

`intake` fetches the corpus again when its cache is missing, so the cache can
be deleted while a loop runs. The guard and the audit see only what a tool
call names and what the transcript records. A command that reaches a private
program without naming it, such as a search of the whole home directory,
shows only if the program's name reaches the transcript, and nothing catches
what the model learned in pretraining.
