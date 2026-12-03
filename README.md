# c-to-rust-autoresearch

Bachelor thesis: improving a mechanical C-to-Rust translator through an LLM-driven research loop.

The transpiler starts as a skeleton of stages with a few rules, described in
its [design](crates/transpiler/DESIGN.md); the research loop adds the rest.
[docs/architecture.md](docs/architecture.md) explains how a translation is
evaluated and a loop commit judged.

## Setup

Linux only. Needs [rustup](https://rustup.rs) and, on Ubuntu 24.04:

```sh
sudo apt install clang-18 clang-tidy-18 libclang-rt-18-dev llvm-18 jq bubblewrap socat
```

The evaluator runs agent-written code with bubblewrap, which needs
unprivileged user namespaces. Ubuntu 24.04 restricts them by default, but WSL
does not; lift the restriction with
`sudo sysctl kernel.apparmor_restrict_unprivileged_userns=0`.

`rust-toolchain.toml` pins the Rust version, and the transpiler always calls
`clang-18`, so results stay comparable between runs.

## Use

```sh
cargo run -p transpiler -- input.c -o output.rs
scripts/inspect input.c      # declarations, Clang warnings, clang-tidy, sanitizer run
scripts/inspect output.rs    # rustc and Clippy warnings, unsafe code, rustfmt, run
```

`scripts/inspect` passes further arguments to the program and exits 1 when a
tool reports an error.

The loop agent writes the transpiler, so plain `cargo` commands such as
`cargo test` leave it out, and `cargo run -p eval` builds and runs it in the
sandbox. On a machine with the private sets, build, test or run it directly
only in the sandbox; CI checks it with `--workspace`.

## Evaluation

```sh
cargo run -p eval                          # all programs in bench/dev
cargo run -p eval -- --only g1 --json results.json
cargo run -p eval -- --translations DIR   # existing translations DIR/NAME.rs
```

The evaluator builds the transpiler in the sandbox, from a copy of the
checkout without its ignored files, and compares every `.c` program in the
benchmark directory with its translation. A translation passes when it
compiles as safe Rust and, with overflow checks on, prints the same standard
output and exits with the same code as the C program on every input. Program
names start with their difficulty group, for example `g1_gcd.c`.

It prints one stage per program, details for failures, pass counts per group
and `SCORE passed/total`. For a pass with fuzzed inputs it adds
`fuzz: STAGE`, and the last line, `FUZZ held/fuzzed`, counts the passes with
fuzzed inputs and how many of them also pass those. Fuzzed inputs do not
change whether a translation passes. `--json` also writes tool versions, the
commit, and per-program results with warning counts by lint and idiomaticity
counts.

## Benchmarks

[bench/](bench/README.md) holds the development set, converted from DARPA's
TRACTOR test corpus. The validation and held-out sets are private, and so are a
transfer set and a second validation set from IBM's Project CodeNet.

## Research loop

The loop agent follows [loop/program.md](loop/program.md): one translation rule
per commit, each listed in the
[rule catalogue](crates/transpiler/CATALOGUE.md), or one refactoring that
prepares later rules. The gate decides whether a
commit stays:

```sh
cargo run -p eval --bin gate -- PRIVATE_DIR BASE CANDIDATE [--usage FILE] [--dev-only] [--strict] [--run ID]
```

It keeps a candidate that changes only the transpiler when the development
score rises, or for a candidate of `fix(transpiler)` and
`refactor(transpiler)` commits does not drop,
and the validation score does not drop, and prints only the development
results and the decision. With `--dev-only` the development score alone
decides. With `--strict` a score counts only the strict passes: those that
switch no lint off, never give up freeing memory and keep no scalars as
bytes. It never evaluates the held-out set. Run it from this checkout, which
the loop agent cannot write, at a clean main.

### A driver

One agent can drive the work from a T3 Code thread, with its memory of what
came before and the whole transpiler in view. It follows
[loop/driver.md](loop/driver.md):

```sh
~/src/c-to-rust-autoresearch/loop/seal PRIVATE_DIR
~/src/c-to-rust-autoresearch/loop/drive RUN PRIVATE_DIR WORK_DIR
```

`loop/seal` takes every permission from the held-out and transfer programs,
the corpus cache and the logs that hold their results, so that nothing opens
them by accident; `loop/seal --open` gives them back. `loop/drive` makes the
branch `run/RUN` for the commits the gate keeps and the worktree `WORK_DIR`
on `work/RUN` for the driver, with settings that keep it out of the private
directory and off the web. The driver's thread is started in `WORK_DIR`.

Without a terminal: as the T3 Code project's action that runs on worktree
creation and finishes before the agent starts, `loop/drive` prepares the
worktree of every new thread, which it takes in place of making one:

```sh
"$T3CODE_PROJECT_ROOT/loop/drive" "$(basename "$T3CODE_WORKTREE_PATH")" PRIVATE_DIR "$T3CODE_WORKTREE_PATH"
```

A new thread in a new worktree whose first message is "drive" is then a
driver, and its run has the worktree's name. The driver
builds and tests the transpiler with `loop/cargo`, which runs cargo in a
sandbox without the home directory or network, and has each commit judged
with `local/judge`, which runs the strict gate on its worktree's commit
against `run/RUN` and moves that branch on keep. After a stretch of work,
`loop/audit RUN` audits the driver's transcripts.

### Sessions in a sandbox

The loop agent works in its own clone, which keeps it away from the private
programs. After each of its sessions, `loop/round` audits the session's
transcripts, runs the gate on its commit, keeps the commit on main or drops
it, and makes a fresh clone for the next session:

```sh
loop/setup PRIVATE_DIR LOOP_DIR [DENIED_DIR...]
~/src/c-to-rust-autoresearch/loop/round [--github] PRIVATE_DIR LOOP_DIR [DENIED_DIR...]
```

Run `loop/round` by this checkout's absolute path, never the clone's copy.
Each session runs in the clone itself, not in a worktree of it, and in Claude
Code, whose transcripts the audit reads.
[docs/architecture.md](docs/architecture.md#keeping-the-loop-agent-out) says
what the scripts do; the audit runs on its own too:

```sh
cargo run -p transcripts --bin audit -- PRIVATE_DIR ~/.claude/projects/LOOP_PROJECT
```

With `--github`, CI and CodeRabbit check the loop's commits as they would a
contributor's. At most every two hours, the round publishes the commits kept
since the last batch as a pull request of their own, stacked on the one
before, so that each batch is reviewed while the loop goes on. It merges the
stack from the bottom by fast-forward once CodeRabbit has reviewed it with
every thread resolved and a head's checks pass. Open review comments and
failed checks come back to the agent in the next clone, and the round posts
the agent's replies; the agent itself never reaches GitHub. When CodeRabbit
disputes a reply, the thread goes back to the agent; after the second dispute
it waits for the owner. The round prints what waits for the owner: such
threads, a check that ended without failing or passing, and commits that
reach GitHub's `main` or a `loop/` branch some other way. Pull those on
`main` into this checkout's main between rounds, then make the clone afresh
with `loop/setup`.

For measured runs, `loop/run` runs the loop unattended for a fixed number of
sessions, each a headless Claude Code session in a fresh clone followed by a
round:

```sh
~/src/c-to-rust-autoresearch/loop/run [--dev-only] [--strict] [--model MODEL] [--effort LEVEL] RUN SESSIONS PRIVATE_DIR LOOP_DIR [DENIED_DIR...]
```

A run keeps its commits on its own branch `run/RUN`, which starts from main
with main's transpiler, the skeleton, and the gate logs
it to `PRIVATE_DIR/runs/RUN/log.jsonl`. Each session runs in a bubblewrap
sandbox, [described here](docs/architecture.md#the-sandbox): a read-only
file system without the home directory, `/tmp`, `/run` and the private
places, in which only its clone and its transcripts are writable, and whose
only network is the model API. Claude Code must therefore be its native
install and reach the API through a proxy on this machine, at
`ANTHROPIC_BASE_URL=http://127.0.0.1:PORT` in its settings or the
environment. The run logs each session's times and exit codes to
`local/runs/RUN/sessions`. It publishes nothing, sets aside a session whose
calls named only places that the sandbox hid, and stops early after a failed
session or round, or when the audit finds contact with the private sets.

After a run, while no other is going, the transfer set and the held-out set
are evaluated on the run's start and on every commit its gate kept:

```sh
cargo run -p eval --bin transfer -- PRIVATE_DIR RUN [--set held-out] [--jobs N]
```

It builds each commit's transpiler as the gate does, appends the results to
`PRIVATE_DIR/runs/RUN/transfer.jsonl` or `held-out.jsonl`, skips commits
already there and prints no results. With `--set validation-codenet` it
evaluates the second validation set, which is not sealed, in the same way
while a run is paused.

## Model usage

```sh
cargo run -p transcripts --bin usage -- ~/.claude/projects/-home-$USER-src-c-to-rust-autoresearch
cargo run -p transcripts --bin usage -- --since 2026-11-04T20:00:00Z --until 2026-11-05T00:00:00Z DIR
```

`usage` sums the tokens that Claude Code records in its session transcripts,
per model and per session, and counts requests by reasoning effort. Claude
Code names the transcript directory after the working directory, so a
worktree has its own directory. `--since` and `--until` limit
the sums to one loop iteration or another time window.

## Acknowledgements

For project work performed on bwUniCluster, the following acknowledgement applies:

> This work was performed on the computational resource bwUniCluster funded
> by the Ministry of Science, Research and the Arts Baden-Württemberg and the
> Universities of the State of Baden-Württemberg, Germany, within the framework
> program bwHPC.
