//! Samples programs from IBM's Project CodeNet into the private transfer set,
//! which shows whether rules learned on TRACTOR carry over to programs from
//! another source. No loop sees it or selects on it. Families are taken in a
//! seeded order, and a family's program is the first of its accepted C
//! solutions, in a seeded order, that is a valid reference on CodeNet's sample
//! input and prints CodeNet's expected output. Only counts are printed.
//!
//! With `--validation` it samples a second validation set from the families
//! that follow in that order, since TRACTOR gives too few validation programs
//! for a score that moves. The transfer set stays as it is.
//!
//! With `--practice OUT_DIR` it samples a practice set from the families after
//! those of both private sets and writes it outside the private directory:
//! programs that a driver may read, to count what the transpiler refuses in
//! programs of this source. Both private sets stay as they are. With
//! `--after EARLIER_DIR` it starts after the families that earlier practice
//! sets tried as well, so that a second practice set shares no family with the
//! first.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: codenet CODENET_DIR PRIVATE_DIR [--validation | --practice OUT_DIR [--after EARLIER_DIR]...]\n\
     CODENET_DIR is an unpacked Project_CodeNet; keep it outside this repository.\n\
     Writes PRIVATE_DIR/transfer and PRIVATE_DIR/codenet.json. With --validation\n\
     it writes PRIVATE_DIR/validation-codenet and\n\
     PRIVATE_DIR/validation-codenet.json instead, from the families after those\n\
     that the transfer set tried, and leaves the transfer set as it is. With\n\
     --practice it writes a practice set, with its report codenet-practice.json,\n\
     to OUT_DIR, which must not exist and must lie outside PRIVATE_DIR, from the\n\
     families after those that both private sets tried, and writes nothing to\n\
     PRIVATE_DIR. Nobody reads OUT_DIR before `near-copies PRIVATE_DIR --pool\n\
     OUT_DIR` has deleted its near-copies of private programs. Each EARLIER_DIR\n\
     holds an earlier practice set, given in the order they were built, which\n\
     must lie outside PRIVATE_DIR; the practice set starts after the families\n\
     that they tried as well.";

/// One of the sets: its directory, the report of it and its number of
/// programs. The private sets lie in the private directory with their reports
/// beside them; the practice set lies with its report in a directory of its
/// own.
#[derive(Clone, Copy)]
struct Set {
    name: &'static str,
    report: &'static str,
    size: usize,
    /// The sets before it, in their order: it starts after the families that
    /// they tried.
    follows: &'static [Set],
    /// The directories of earlier practice sets, in the order they were
    /// built: a practice set starts after the families that they tried too.
    after: &'static [PathBuf],
}

const TRANSFER: Set = Set {
    name: "transfer",
    report: "codenet.json",
    size: 200,
    follows: &[],
    after: &[],
};
const VALIDATION: Set = Set {
    name: "validation-codenet",
    report: "validation-codenet.json",
    size: 300,
    follows: &[TRANSFER],
    after: &[],
};
const PRACTICE: Set = Set {
    name: "codenet-practice",
    report: bench::PRACTICE_REPORT,
    size: 600,
    follows: &[TRANSFER, VALIDATION],
    after: &[],
};
/// CodeNet's list of identical problems, a cluster per line.
const CLUSTERS: &str = "derived/duplicates/identical_problem_clusters";
/// Solutions tried per family, so that a problem whose solutions all fail
/// costs a bounded time.
const TRIES: usize = 10;
const NOTICE: &str = "Programs and inputs from IBM's Project CodeNet,
https://github.com/IBM/Project_CodeNet, under the Community Data License
Agreement - Permissive, Version 2.0, https://cdla.dev/permissive-2-0/.
";

struct Solution {
    problem: String,
    submission: String,
    path: PathBuf,
}

struct Program {
    name: String,
    solution: String,
    source: Vec<u8>,
    stdin: String,
    signals: Vec<&'static str>,
}

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let Some((codenet, private, set, out)) = parse(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match sample(codenet, private, set, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

/// The archive, the private directory, the set and the directory of a
/// practice set, or `None` for a usage error.
fn parse(args: &[PathBuf]) -> Option<(&Path, &Path, Set, Option<&Path>)> {
    let flag = |arg: &PathBuf| arg.as_os_str().as_encoded_bytes().starts_with(b"-");
    // An empty directory would be the current one.
    let dir = |arg: &PathBuf| !arg.as_os_str().is_empty() && !flag(arg);
    match args {
        [codenet, private] if !flag(codenet) && !flag(private) => {
            Some((codenet, private, TRANSFER, None))
        }
        [codenet, private, last]
            if !flag(codenet) && !flag(private) && last.as_os_str() == "--validation" =>
        {
            Some((codenet, private, VALIDATION, None))
        }
        [codenet, private, last, out, after @ ..]
            if !flag(codenet)
                && !flag(private)
                && last.as_os_str() == "--practice"
                && dir(out)
                && after.len() % 2 == 0
                && after
                    .chunks(2)
                    .all(|pair| pair[0].as_os_str() == "--after" && dir(&pair[1])) =>
        {
            // The set lasts as long as the run.
            let after = after.chunks(2).map(|pair| pair[1].clone()).collect();
            let set = Set {
                after: Vec::leak(after),
                ..PRACTICE
            };
            Some((codenet, private, set, Some(out.as_path())))
        }
        _ => None,
    }
}

/// Samples `set`. A private set goes into `private`; one that may be read
/// goes with its report to `out`, a directory of its own outside `private`.
///
/// The paths are checked first and used afterwards, so no other process may
/// replace a directory or a report on them while the tool runs. Nothing
/// here enforces that: run it while no agent, gate or replay runs.
fn sample(codenet: &Path, private: &Path, set: Set, out: Option<&Path>) -> Result<(), String> {
    let size = set.size;
    let after = resolved(set.after, private)?;
    if let Some(out) = out {
        outside(out, private)?;
        // The solutions are built and run in a scratch directory.
        let temp = std::env::temp_dir();
        apart(&temp, private)?;
        clear_of(out, &temp, &after)?;
    }
    let seed = bench::mix(bench::seed(private)? ^ bench::fnv("codenet"));
    let families = families(codenet)?;
    let mut order: Vec<&String> = families.keys().collect();
    order.sort_by_key(|family| (bench::mix(seed ^ bench::fnv(family)), *family));
    let datasets = datasets(codenet)?;
    // A later set starts where the sets before it stopped, which their reports
    // give as numbers of families. That is the same place only in the same
    // order: the families of an earlier set's programs must all be among those
    // it tried, it must have started where the set before it stopped, and the
    // last family a private set tried must be one of them, since a set of its
    // full size stopped at its last program. The archive must also still put each of
    // its programs' problems into the family the program is named after: a
    // problem that moved to a later family would be taken a second time.
    let mut skipped: usize = 0;
    let named = match set.follows {
        [] => BTreeMap::new(),
        _ => family_names(&read(&codenet.join(CLUSTERS))?)?,
    };
    let private_reports = set
        .follows
        .iter()
        .map(|earlier| (*earlier, private.join(earlier.report), false));
    let practice_reports = after
        .iter()
        .map(|dir| (PRACTICE, dir.join(PRACTICE.report), true));
    let mut private_end = 0;
    for (earlier, path, practice) in private_reports.chain(practice_reports) {
        let text = if practice {
            read_plain(&path)?
        } else {
            read(&path)?
        };
        let report = earlier_set(&path, &text, earlier, families.len())?;
        let unfit = |what: &str| {
            format!(
                "{} {what}; the {} set is from another archive or seed",
                path.display(),
                earlier.name
            )
        };
        // A set that may be read starts only after whole private sets: a
        // report that lost programs would end before the families of the
        // programs it lost. Whole is the size the tool gives the set, with a
        // family of its own for each program; what the report says its size is
        // could be wrong with the rest. An earlier practice set has lost its
        // near-copies of private programs, maybe the one of its last family,
        // so it is held only to what it still says. That is enough: a wrong
        // count there cannot reach a private set. One that is too small makes
        // this set share families with an earlier practice set, which may be
        // read anyway; one that is too large skips unused families or leaves
        // too few for this set. `near-copies --pool` cleans this set against
        // the private sets before anyone reads it.
        // A report that tried no family fits wherever it stands, so it could
        // be given twice, or in place of a set that did try families.
        if practice && report.tried == 0 {
            return Err(unfit("tried no families"));
        }
        if out.is_some()
            && !practice
            && !(report.full
                && report.sources.len() == earlier.size
                && report.families.len() == earlier.size)
        {
            return Err(unfit("is not a whole set"));
        }
        let Some(end) = skipped
            .checked_add(report.tried)
            .filter(|end| *end <= order.len())
        else {
            return Err(unfit("tried more families than this archive has"));
        };
        let tried: BTreeSet<&str> = order[skipped..end]
            .iter()
            .map(|family| family.as_str())
            .collect();
        let last = end.checked_sub(1).and_then(|at| order.get(at));
        if report.skipped != skipped
            || !report.families.iter().all(|f| tried.contains(f.as_str()))
            || (!practice
                && report.full
                && !last.is_some_and(|last| report.families.contains(*last)))
        {
            return Err(unfit("does not fit the order of this archive's families"));
        }
        if report
            .sources
            .iter()
            .any(|(family, problem)| named.get(problem).unwrap_or(problem) != family)
        {
            return Err(unfit(
                "names a program after another family than this archive puts its problem in",
            ));
        }
        skipped = end;
        if !practice {
            private_end = end;
        }
    }

    let scratch = eval::Scratch::new("codenet")?;
    let mut programs = Vec::new();
    let mut excluded: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut tried = 0;
    for family in order.into_iter().skip(skipped) {
        if programs.len() == size {
            break;
        }
        tried += 1;
        let mut solutions: Vec<&Solution> = families[family].iter().collect();
        solutions.sort_by_key(|solution| {
            let key = format!("{}/{}", solution.problem, solution.submission);
            (bench::mix(seed ^ bench::fnv(&key)), key)
        });
        let mut found = None;
        for solution in solutions.into_iter().take(TRIES) {
            let work = scratch.join(&solution.submission);
            match check(codenet, family, solution, &work)? {
                Ok(program) => {
                    found = Some((program, &solution.problem));
                    break;
                }
                Err(reason) => *excluded.entry(reason).or_default() += 1,
            }
        }
        match found {
            Some(found) => programs.push(found),
            None => *excluded.entry("family_without_program").or_default() += 1,
        }
    }
    if programs.is_empty() {
        return Err("no CodeNet program passed; check the excluded reasons".to_owned());
    }
    // The transfer set is as large as the first families give; a later set
    // that is smaller than its report says would be read as a whole one.
    if !set.follows.is_empty() && programs.len() < size {
        return Err(format!(
            "only {} of {size} programs in the families that follow; nothing was written",
            programs.len()
        ));
    }

    let dir = match out {
        // Never an existing directory: what is there may be read already, and
        // a private set must not be cleared by a wrong path.
        Some(out) => {
            std::fs::create_dir(out)
                .map_err(|err| format!("cannot create {}: {err}", out.display()))?;
            out.to_owned()
        }
        None => {
            let dir = private.join(set.name);
            clear(&dir)?;
            dir
        }
    };
    write(&dir.join("NOTICE"), NOTICE)?;
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_dataset: BTreeMap<&str, usize> = BTreeMap::new();
    for (program, problem) in &programs {
        write_program(program, &dir)?;
        *groups.entry(program.name[..2].to_owned()).or_default() += 1;
        let dataset = datasets.get(*problem).map_or("?", String::as_str);
        *by_dataset.entry(dataset).or_default() += 1;
    }
    let mut report = serde_json::json!({
        "source": "IBM Project CodeNet",
        "size": size,
        "tries": TRIES,
        "families": families.len(),
        "families_tried": tried,
        "programs": programs.iter().map(|(program, problem)| serde_json::json!({
            "name": program.name,
            "source": program.solution,
            "dataset": datasets.get(*problem),
            "signals": program.signals,
        })).collect::<Vec<_>>(),
        "excluded": excluded,
    });
    if !set.follows.is_empty() {
        report["families_skipped"] = skipped.into();
    }
    let beside = if out.is_some() {
        dir.as_path()
    } else {
        private
    };
    write(&beside.join(set.report), &format!("{report:#}\n"))?;

    println!(
        "{}: {} programs from {tried} of {} families",
        set.name,
        programs.len(),
        families.len()
    );
    if !set.follows.is_empty() {
        let names: Vec<&str> = set.follows.iter().map(|earlier| earlier.name).collect();
        println!(
            "after the {private_end} families that {} tried, which hold all their programs",
            names.join(" and ")
        );
    }
    if !set.after.is_empty() {
        println!(
            "and the {} families that the practice sets given with --after tried",
            skipped - private_end
        );
    }
    println!("excluded: {excluded:?}");
    println!("groups: {groups:?}");
    println!("datasets: {by_dataset:?}");
    Ok(())
}

/// Stops unless `out` is a new directory outside `private`: a set that may be
/// read is never written among the private sets or over an earlier one.
fn outside(out: &Path, private: &Path) -> Result<(), String> {
    if out.symlink_metadata().is_ok() {
        return Err(format!(
            "{} exists already; nothing was written",
            out.display()
        ));
    }
    apart(parent(out), private)
}

/// The directory that `out` is created in.
fn parent(out: &Path) -> &Path {
    match out.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// The earlier practice sets' directories `after`, each resolved once and
/// kept apart from `private`, so that what is checked is what is read.
fn resolved(after: &[PathBuf], private: &Path) -> Result<Vec<PathBuf>, String> {
    after
        .iter()
        .map(|dir| {
            let real = dir
                .canonicalize()
                .map_err(|err| format!("cannot resolve {}: {err}", dir.display()))?;
            apart(&real, private)?;
            Ok(real)
        })
        .collect()
}

/// Stops when the new set `out` or the scratch directory `temp` would lie in
/// one of the earlier practice sets `after`. A driver may read those already,
/// and the new set may be read only once `near-copies --pool` has cleaned it.
fn clear_of(out: &Path, temp: &Path, after: &[PathBuf]) -> Result<(), String> {
    for earlier in after {
        for dir in [parent(out), temp] {
            within(dir, earlier, "an earlier practice set")?;
        }
    }
    Ok(())
}

/// Stops when the directory `dir`, as it is on disk, is the private directory
/// or lies in it.
fn apart(dir: &Path, private: &Path) -> Result<(), String> {
    within(dir, private, "the private directory")
}

/// Stops when the directory `dir`, as it is on disk, is `other` or lies in
/// it; `what` names `other`.
fn within(dir: &Path, other: &Path, what: &str) -> Result<(), String> {
    let real = |path: &Path| {
        path.canonicalize()
            .map_err(|err| format!("cannot resolve {}: {err}", path.display()))
    };
    if real(dir)?.starts_with(real(other)?) {
        return Err(format!(
            "{} lies in {what}; nothing was written",
            dir.display()
        ));
    }
    Ok(())
}

/// What the report of an earlier set says of it: how many families in the
/// order it skipped and tried, and the families of its programs.
struct Earlier {
    skipped: usize,
    tried: usize,
    /// Whether it has as many programs as it was to have.
    full: bool,
    families: BTreeSet<String>,
    /// Each program's family, as its name gives it, and the problem its
    /// solution was taken from.
    sources: Vec<(String, String)>,
}

/// The report at `path`, which must be a plain file of its own: through a
/// link an earlier practice set's report could be one of the private
/// directory. What is checked is the file that was opened and what is read
/// is that file, so that the path cannot be changed to a link in between;
/// the path must still name the opened file after the open. It is a regular
/// file before the open as well, since opening a FIFO would wait for a
/// writer.
fn read_plain(path: &Path) -> Result<String, String> {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    let unread = |err: std::io::Error| format!("cannot read {}: {err}", path.display());
    let refused = || {
        format!(
            "{} is no plain file of its own; nothing was written",
            path.display()
        )
    };
    if !path
        .symlink_metadata()
        .map_err(unread)?
        .file_type()
        .is_file()
    {
        return Err(refused());
    }
    let mut file = std::fs::File::open(path).map_err(unread)?;
    let opened = file.metadata().map_err(unread)?;
    let named = path.symlink_metadata().map_err(unread)?;
    if !opened.file_type().is_file()
        || opened.nlink() != 1
        || !named.file_type().is_file()
        || (named.dev(), named.ino()) != (opened.dev(), opened.ino())
    {
        return Err(refused());
    }
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(unread)?;
    Ok(text)
}

/// The set `earlier`, from its report `text` at `path`, taken from an
/// archive of `families` families. A later set starts where it stopped,
/// which is the same place only in the same archive.
fn earlier_set(path: &Path, text: &str, earlier: Set, families: usize) -> Result<Earlier, String> {
    let wrong = |what: &str| format!("{} {what}", path.display());
    let report: serde_json::Value =
        serde_json::from_str(text).map_err(|err| wrong(&format!("is no JSON: {err}")))?;
    if report["families"] != families {
        return Err(wrong(&format!(
            "counts other families than this archive has; the {} set is from another one",
            earlier.name
        )));
    }
    let count = |field: &str| {
        report[field]
            .as_u64()
            .and_then(|count| usize::try_from(count).ok())
    };
    let tried =
        count("families_tried").ok_or_else(|| wrong("does not say how many families it tried"))?;
    // The transfer set is the first and says nothing of families before it.
    let skipped = match earlier.follows {
        [] => 0,
        _ => count("families_skipped")
            .ok_or_else(|| wrong("does not say how many families it skipped"))?,
    };
    let programs = report["programs"]
        .as_array()
        .ok_or_else(|| wrong("lists no programs"))?;
    let sources = programs
        .iter()
        .map(|program| {
            let name = program["name"]
                .as_str()
                .ok_or_else(|| wrong("has a program without a name"))?;
            let problem = program["source"]
                .as_str()
                .and_then(|source| source.split_once('/'))
                .map(|(problem, _)| problem)
                .ok_or_else(|| wrong("has a program without a source"))?;
            Ok((family_of(name).to_owned(), problem.to_owned()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let families = sources.iter().map(|(family, _)| family.clone()).collect();
    let full = report["size"] == programs.len();
    Ok(Earlier {
        skipped,
        tried,
        full,
        families,
        sources,
    })
}

/// The family in a program's name, `gN_cn_FAMILY`.
fn family_of(name: &str) -> &str {
    name.split_once("_cn_").map_or(name, |(_, family)| family)
}

/// The accepted C solutions of every problem with a verified sample input and
/// output, by family: identical problems form one family, named after its
/// first problem.
fn families(codenet: &Path) -> Result<BTreeMap<String, Vec<Solution>>, String> {
    let io = codenet.join("derived/input_output");
    let unverified: BTreeSet<String> = read(&io.join("unverified_accepted_solutions.txt"))?
        .split_whitespace()
        .map(problem_id)
        .collect::<Result<_, _>>()?;
    let clusters = read(&codenet.join(CLUSTERS))?;
    let family = family_names(&clusters)?;
    let mut families: BTreeMap<String, Vec<Solution>> = BTreeMap::new();
    for dir in eval::entries(&codenet.join("data"))? {
        let problem = file_name(&dir);
        let sample = io.join("data").join(&problem);
        if !dir.join("C").is_dir()
            || unverified.contains(&problem)
            || !sample.join("input.txt").is_file()
            || !sample.join("output.txt").is_file()
        {
            continue;
        }
        let metadata = read(&codenet.join("metadata").join(format!("{problem}.csv")))?;
        let mut rows = metadata.lines().map(fields);
        let header = rows.next().unwrap_or_default();
        let column = |name: &str| {
            header
                .iter()
                .position(|field| field == name)
                .ok_or_else(|| format!("{problem}.csv has no column {name}"))
        };
        let (id, language, extension, status) = (
            column("submission_id")?,
            column("language")?,
            column("filename_ext")?,
            column("status")?,
        );
        for row in rows {
            let field = |i: usize| row.get(i).map_or("", String::as_str);
            if field(language) != "C" || field(status) != "Accepted" {
                continue;
            }
            let path = dir
                .join("C")
                .join(format!("{}.{}", field(id), field(extension)));
            if path.is_file() {
                let name = family.get(&problem).unwrap_or(&problem);
                families.entry(name.clone()).or_default().push(Solution {
                    problem: problem.clone(),
                    submission: field(id).to_owned(),
                    path,
                });
            }
        }
    }
    Ok(families)
}

/// A problem ID such as `p02345`, so that a file in another format fails
/// instead of filtering or merging nothing.
fn problem_id(id: &str) -> Result<String, String> {
    match id.strip_prefix('p') {
        Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            Ok(id.to_owned())
        }
        _ => Err(format!("{id:?} is not a CodeNet problem ID")),
    }
}

/// For each problem in a cluster of identical problems, the cluster's
/// smallest problem ID.
fn family_names(clusters: &str) -> Result<BTreeMap<String, String>, String> {
    let mut parent: BTreeMap<String, String> = BTreeMap::new();
    fn root(parent: &BTreeMap<String, String>, mut id: String) -> String {
        while let Some(next) = parent.get(&id) {
            id = next.clone();
        }
        id
    }
    for line in clusters.lines() {
        let ids: Vec<String> = line
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(problem_id)
            .collect::<Result<_, _>>()?;
        for pair in ids.windows(2) {
            let (a, b) = (
                root(&parent, pair[0].clone()),
                root(&parent, pair[1].clone()),
            );
            // The smaller ID is the root, so the root is the cluster's smallest.
            match a.cmp(&b) {
                std::cmp::Ordering::Less => parent.insert(b, a),
                std::cmp::Ordering::Greater => parent.insert(a, b),
                std::cmp::Ordering::Equal => None,
            };
        }
    }
    let ids: Vec<String> = parent.keys().cloned().collect();
    Ok(ids
        .into_iter()
        .map(|id| (id.clone(), root(&parent, id)))
        .collect())
}

/// Each problem's dataset, AIZU or AtCoder, for the report.
fn datasets(codenet: &Path) -> Result<BTreeMap<String, String>, String> {
    let list = read(&codenet.join("metadata/problem_list.csv"))?;
    let mut rows = list.lines().map(fields);
    let header = rows.next().unwrap_or_default();
    let column = |name: &str| header.iter().position(|field| field == name);
    let (Some(id), Some(dataset)) = (column("id"), column("dataset")) else {
        return Err("problem_list.csv has no id or dataset column".to_owned());
    };
    Ok(rows
        .filter_map(|row| Some((row.get(id)?.clone(), row.get(dataset)?.clone())))
        .collect())
}

/// The fields of a CSV line; a quoted field may hold commas and doubled quotes.
fn fields(line: &str) -> Vec<String> {
    let (mut fields, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            _ => field.push(c),
        }
    }
    fields.push(field);
    fields
}

/// The solution as a program of the transfer set, or why not.
fn check(
    codenet: &Path,
    family: &str,
    solution: &Solution,
    work: &Path,
) -> Result<Result<Program, &'static str>, String> {
    std::fs::create_dir_all(work)
        .map_err(|err| format!("cannot create {}: {err}", work.display()))?;
    let sample = codenet
        .join("derived/input_output/data")
        .join(&solution.problem);
    let source = std::fs::read(&solution.path)
        .map_err(|err| format!("cannot read {}: {err}", solution.path.display()))?;
    let Ok(text) = std::str::from_utf8(&source) else {
        return Ok(Err("source_not_utf8"));
    };
    // The spec holds standard input as text.
    let Ok(stdin) = String::from_utf8(read_bytes(&sample.join("input.txt"))?) else {
        return Ok(Err("input_not_utf8"));
    };
    let expected = read_bytes(&sample.join("output.txt"))?;
    let input = eval::Input {
        name: "sample".to_owned(),
        args: Vec::new(),
        stdin: stdin.clone().into_bytes(),
    };
    if bench::parses_numbers_unchecked(text) && !bench::numbers_fit_int(&input) {
        return Ok(Err("numbers_beyond_int"));
    }
    let c_file = work.join("main.c");
    std::fs::write(&c_file, &source)
        .map_err(|err| format!("cannot write {}: {err}", c_file.display()))?;
    // Only a compiler's failure excludes the solution; any other error would
    // change the set without a reason.
    let references = match eval::References::build(&c_file, &[], work) {
        Ok(references) => references,
        Err(err) if err.starts_with("c_build:") => return Ok(Err("c_build")),
        Err(err) => return Err(err),
    };
    let run = match references.check(&input) {
        Ok(run) => run,
        Err(reason) => return Ok(Err(reason)),
    };
    // Online judges accept trailing spaces and blank lines.
    if judged(&run.stdout) != judged(&expected) {
        return Ok(Err("c_differs_from_expected"));
    }
    let (group, signals) = bench::classify(&c_file)?;
    Ok(Ok(Program {
        name: format!("g{group}_cn_{family}"),
        solution: format!("{}/{}", solution.problem, solution.submission),
        source,
        stdin,
        signals,
    }))
}

/// Output as an online judge compares it: without carriage returns, trailing
/// spaces and trailing blank lines.
fn judged(output: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(output).replace("\r\n", "\n");
    let mut lines: Vec<String> = text
        .lines()
        .map(|line| line.trim_end().to_owned())
        .collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

fn write_program(program: &Program, dir: &Path) -> Result<(), String> {
    let base = dir.join(&program.name);
    let c_file = base.with_extension("c");
    std::fs::write(&c_file, &program.source)
        .map_err(|err| format!("cannot write {}: {err}", c_file.display()))?;
    let json = serde_json::json!({
        "source": format!("Project CodeNet {}", program.solution),
        "signals": program.signals,
        "inputs": [{"name": "sample", "args": [], "stdin": program.stdin}],
    });
    write(&base.with_extension("json"), &format!("{json:#}\n"))
}

/// Removes earlier programs and their inputs, so a rerun leaves no stale ones.
fn clear(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    for path in eval::entries(dir)? {
        let name = file_name(&path);
        if name.starts_with('g') && (name.ends_with(".c") || name.ends_with(".json")) {
            std::fs::remove_file(&path)
                .map_err(|err| format!("cannot remove {}: {err}", path.display()))?;
        }
    }
    Ok(())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|err| format!("cannot read {}: {err}", path.display()))
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|err| format!("cannot read {}: {err}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|err| format!("cannot write {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_fields_keep_quoted_commas_and_quotes() {
        assert_eq!(
            fields(r#"p1,"A, ""B""",AtCoder"#),
            ["p1", r#"A, "B""#, "AtCoder"]
        );
        assert_eq!(fields("a,,b"), ["a", "", "b"]);
    }

    #[test]
    fn identical_problems_are_named_after_the_smallest() {
        let names = family_names("p3,p2\np5,p3,\np7\n").unwrap();
        assert_eq!(names["p3"], "p2");
        assert_eq!(names["p5"], "p2");
        assert!(!names.contains_key("p7"));
        assert!(!names.contains_key(""));
        assert!(family_names("p3;p2\n").is_err());
        assert!(family_names("s1,p2\n").is_err());
    }

    #[test]
    fn output_is_compared_as_a_judge_does() {
        assert_eq!(judged(b"1 2 \r\n3\n\n"), judged(b"1 2\n3"));
        assert_ne!(judged(b"1 2\n3"), judged(b"1  2\n3"));
    }

    /// A CodeNet tree with problems p1 to p4: p2 is identical to p1, p3's
    /// sample is unverified and p4 has no accepted C solution.
    fn codenet(dir: &Path) {
        let solution = |problem: &str, id: &str, status: &str, source: &str| {
            let c = dir.join("data").join(problem).join("C");
            std::fs::create_dir_all(&c).unwrap();
            std::fs::write(c.join(format!("{id}.c")), source).unwrap();
            format!("{id},{problem},u1,0,C,C (GCC),c,{status},0,0,1,1/1\n")
        };
        let header = "submission_id,problem_id,user_id,date,language,original_language,filename_ext,status,cpu_time,memory,code_size,accuracy\n";
        let doubled = "#include <stdio.h>\nint main(void) { int n; scanf(\"%d\", &n); printf(\"%d \\n\", 2 * n); return 0; }\n";
        let wrong = "#include <stdio.h>\nint main(void) { printf(\"0\\n\"); return 0; }\n";
        let metadata = dir.join("metadata");
        std::fs::create_dir_all(&metadata).unwrap();
        let rows = [
            ("p1", vec![solution("p1", "s1", "Accepted", wrong)]),
            ("p2", vec![solution("p2", "s2", "Accepted", doubled)]),
            ("p3", vec![solution("p3", "s3", "Accepted", doubled)]),
            ("p4", vec![solution("p4", "s4", "Wrong Answer", doubled)]),
        ];
        for (problem, rows) in rows {
            std::fs::write(
                metadata.join(format!("{problem}.csv")),
                format!("{header}{}", rows.concat()),
            )
            .unwrap();
            let sample = dir.join("derived/input_output/data").join(problem);
            std::fs::create_dir_all(&sample).unwrap();
            std::fs::write(sample.join("input.txt"), "21\n").unwrap();
            std::fs::write(sample.join("output.txt"), "42\n").unwrap();
        }
        std::fs::write(
            metadata.join("problem_list.csv"),
            "id,name,dataset\np1,\"One, two\",AtCoder\np2,Two,AtCoder\np3,Three,AIZU\np4,Four,AIZU\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("derived/input_output/unverified_accepted_solutions.txt"),
            "p3\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("derived/duplicates")).unwrap();
        std::fs::write(
            dir.join("derived/duplicates/identical_problem_clusters"),
            "p1,p2\n",
        )
        .unwrap();
    }

    #[test]
    fn a_family_gets_the_first_solution_that_passes() {
        let scratch = eval::Scratch::new("codenet-test").unwrap();
        let (tree, private) = (scratch.join("codenet"), scratch.join("private"));
        codenet(&tree);
        std::fs::create_dir_all(private.join("transfer")).unwrap();
        std::fs::write(private.join("seed"), "1f\n").unwrap();
        std::fs::write(private.join("transfer/g1_cn_old.c"), "stale").unwrap();
        sample(&tree, &private, TRANSFER, None).unwrap();

        // p1 and p2 are one family, in which only p2's solution is right.
        // p3's sample is unverified and p4 has no accepted solution.
        let mut names: Vec<String> = eval::entries(&private.join("transfer"))
            .unwrap()
            .iter()
            .map(|path| file_name(path))
            .collect();
        names.sort();
        assert_eq!(names, ["NOTICE", "g1_cn_p1.c", "g1_cn_p1.json"]);
        let spec = eval::spec(&private.join("transfer/g1_cn_p1.c")).unwrap();
        assert_eq!(spec.inputs.len(), 1);
        assert_eq!(spec.inputs[0].stdin, b"21\n");
        let report: serde_json::Value =
            serde_json::from_str(&read(&private.join("codenet.json")).unwrap()).unwrap();
        assert_eq!(report["programs"][0]["source"], "p2/s2");
        assert_eq!(report["programs"][0]["dataset"], "AtCoder");
        assert_eq!(report["families"], 1);
        let first = read(&private.join("codenet.json")).unwrap();
        // The same seed writes the same set.
        sample(&tree, &private, TRANSFER, None).unwrap();
        assert_eq!(read(&private.join("codenet.json")).unwrap(), first);
    }

    /// Adds a problem of its own family with one accepted solution, which
    /// prints what the sample expects or not.
    fn problem(dir: &Path, problem: &str, right: bool) {
        let c = dir.join("data").join(problem).join("C");
        std::fs::create_dir_all(&c).unwrap();
        let printed = if right { "n + n" } else { "n" };
        std::fs::write(
            c.join(format!("s{problem}.c")),
            format!("#include <stdio.h>\nint main(void) {{ int n; scanf(\"%d\", &n); printf(\"%d\\n\", {printed}); return 0; }}\n"),
        )
        .unwrap();
        std::fs::write(
            dir.join("metadata").join(format!("{problem}.csv")),
            format!("submission_id,language,filename_ext,status\ns{problem},C,c,Accepted\n"),
        )
        .unwrap();
        let sample = dir.join("derived/input_output/data").join(problem);
        std::fs::create_dir_all(&sample).unwrap();
        std::fs::write(sample.join("input.txt"), "21\n").unwrap();
        std::fs::write(sample.join("output.txt"), "42\n").unwrap();
    }

    /// The programs that a report lists, in the order they were taken.
    fn listed(private: &Path, report: &str) -> Vec<String> {
        let report: serde_json::Value =
            serde_json::from_str(&read(&private.join(report)).unwrap()).unwrap();
        let programs = report["programs"].as_array().unwrap();
        let name = |program: &serde_json::Value| program["name"].as_str().unwrap().to_owned();
        programs.iter().map(name).collect()
    }

    /// The three sets at sizes that a made-up archive of seven families holds.
    const SMALL_TRANSFER: Set = Set {
        size: 2,
        ..TRANSFER
    };
    const SMALL_VALIDATION: Set = Set {
        size: 2,
        follows: &[SMALL_TRANSFER],
        ..VALIDATION
    };
    const SMALL_PRACTICE: Set = Set {
        size: 3,
        follows: &[SMALL_TRANSFER, SMALL_VALIDATION],
        ..PRACTICE
    };

    /// Every file of a set, with what it holds.
    fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        let file = |path: &PathBuf| (file_name(path), read_bytes(path).unwrap());
        eval::entries(dir).unwrap().iter().map(file).collect()
    }

    #[test]
    fn the_validation_set_follows_the_transfer_set_and_leaves_it_as_it_is() {
        let scratch = eval::Scratch::new("codenet-validation-test").unwrap();
        let (tree, private) = (scratch.join("codenet"), scratch.join("private"));
        codenet(&tree);
        for name in ["p5", "p6", "p7", "p8"] {
            problem(&tree, name, true);
        }
        problem(&tree, "p10", false);
        std::fs::create_dir_all(&private).unwrap();
        // The seed puts p10, which has no program, fourth of the six families.
        std::fs::write(private.join("seed"), "8\n").unwrap();
        let of = |set: Set, size| Set { size, ..set };
        let report = |set: Set| -> serde_json::Value {
            serde_json::from_str(&read(&private.join(set.report)).unwrap()).unwrap()
        };

        // No transfer set to follow.
        assert!(sample(&tree, &private, of(VALIDATION, 2), None).is_err());
        assert!(!private.join(VALIDATION.name).exists());

        // The five families with a program, in their order, as one set.
        sample(&tree, &private, of(TRANSFER, 5), None).unwrap();
        let order = listed(&private, TRANSFER.report);
        assert_eq!(order.len(), 5);

        // A transfer set that tried a family without a program, so that the
        // families it tried are more than its programs.
        let taken = 4;
        sample(&tree, &private, of(TRANSFER, taken), None).unwrap();
        assert_eq!(report(TRANSFER)["families_tried"], taken + 1);
        let rest = 5 - taken;
        let transfer = (
            files(&private.join(TRANSFER.name)),
            read(&private.join(TRANSFER.report)).unwrap(),
        );
        sample(&tree, &private, of(VALIDATION, rest), None).unwrap();
        assert_eq!(listed(&private, TRANSFER.report), order[..taken]);
        assert_eq!(listed(&private, VALIDATION.report), order[taken..]);
        assert_eq!(files(&private.join(TRANSFER.name)), transfer.0);
        assert_eq!(read(&private.join(TRANSFER.report)).unwrap(), transfer.1);
        let validation = files(&private.join(VALIDATION.name));
        assert_eq!(validation.len(), 1 + 2 * rest, "a notice and the programs");
        for name in &order[taken..] {
            assert!(validation.contains_key(&format!("{name}.c")), "{name}");
        }
        assert_eq!(report(VALIDATION)["families_skipped"], taken + 1);
        assert_eq!(report(VALIDATION)["families_tried"], rest);

        // The families that follow hold no more programs than these.
        let err = sample(&tree, &private, of(VALIDATION, rest + 1), None).unwrap_err();
        assert!(err.contains(&format!("only {rest} of")), "{err}");

        // A transfer set that holds one of the families that follow, or that
        // did not stop at its last program, was taken from another order.
        let moved = transfer.1.replace(&order[0], &order[taken]);
        let tried = |tried: usize| format!("\"families_tried\": {tried}");
        let longer = transfer.1.replace(&tried(taken + 1), &tried(taken + 2));
        for other in [&moved, &longer] {
            assert_ne!(other, &transfer.1);
            std::fs::write(private.join(TRANSFER.report), other).unwrap();
            let err = sample(&tree, &private, of(VALIDATION, rest), None).unwrap_err();
            assert!(err.contains("does not fit the order"), "{err}");
        }
        std::fs::write(private.join(TRANSFER.report), &transfer.1).unwrap();

        // In another archive the transfer set stopped at another family.
        problem(&tree, "p9", true);
        let err = sample(&tree, &private, of(VALIDATION, rest), None).unwrap_err();
        assert!(err.contains("another one"), "{err}");
        assert_eq!(files(&private.join(VALIDATION.name)), validation);
    }

    #[test]
    fn the_practice_set_follows_both_private_sets_and_writes_nothing_private() {
        let scratch = eval::Scratch::new("codenet-practice-test").unwrap();
        let (tree, private) = (scratch.join("codenet"), scratch.join("private"));
        let out = scratch.join("practice");
        codenet(&tree);
        for name in ["p5", "p6", "p7", "p8", "p11", "p12"] {
            problem(&tree, name, true);
        }
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(private.join("seed"), "8\n").unwrap();
        let of = |set: Set, size| Set { size, ..set };

        // The seven families with a program, in their order, as one set.
        sample(&tree, &private, of(TRANSFER, 7), None).unwrap();
        let order = listed(&private, TRANSFER.report);
        assert_eq!(order.len(), 7);

        // No second validation set to follow.
        sample(&tree, &private, SMALL_TRANSFER, None).unwrap();
        assert!(sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).is_err());
        assert!(!out.exists());

        sample(&tree, &private, SMALL_VALIDATION, None).unwrap();
        // Every file of the private directory, with what it holds.
        let kept = || -> Vec<BTreeMap<String, Vec<u8>>> {
            let sets = [TRANSFER.name, VALIDATION.name].map(|set| files(&private.join(set)));
            let top: Vec<PathBuf> = eval::entries(&private)
                .unwrap()
                .into_iter()
                .filter(|path| path.is_file())
                .collect();
            let top = top
                .iter()
                .map(|path| (file_name(path), read_bytes(path).unwrap()))
                .collect();
            sets.into_iter().chain([top]).collect()
        };
        let before = kept();
        let entries = eval::entries(&private).unwrap().len();

        // Not into the private directory, and not over a directory that is
        // there, which may hold a set that was read or a private one.
        let inside = private.join("practice");
        let err = sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&inside)).unwrap_err();
        assert!(err.contains("lies in the private directory"), "{err}");
        let there = private.join(VALIDATION.name);
        let err = sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&there)).unwrap_err();
        assert!(err.contains("exists already"), "{err}");
        std::fs::create_dir_all(&out).unwrap();
        let err = sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).unwrap_err();
        assert!(err.contains("exists already"), "{err}");
        std::fs::remove_dir(&out).unwrap();

        // More programs than the families that follow hold: nothing written.
        let err = sample(&tree, &private, of(SMALL_PRACTICE, 4), Some(&out)).unwrap_err();
        assert!(err.contains("only 3 of"), "{err}");
        assert!(!out.exists());

        // A second validation set that tried one family more would reach into
        // the practice set's families, and one that skipped fewer than the
        // transfer set tried would share families with it.
        let validation = read(&private.join(VALIDATION.report)).unwrap();
        let field = |name: &str| -> usize {
            let report: serde_json::Value = serde_json::from_str(&validation).unwrap();
            usize::try_from(report[name].as_u64().unwrap()).unwrap()
        };
        let with = |name: &str, value: usize| {
            let old = format!("\"{name}\": {}", field(name));
            let new = validation.replace(&old, &format!("\"{name}\": {value}"));
            assert_ne!(new, validation);
            new
        };
        let longer = with("families_tried", field("families_tried") + 1);
        let earlier = with("families_skipped", field("families_skipped") - 1);
        for other in [&longer, &earlier] {
            std::fs::write(private.join(VALIDATION.report), other).unwrap();
            let err = sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).unwrap_err();
            assert!(err.contains("does not fit the order"), "{err}");
            assert!(!out.exists());
        }
        // A count that no archive holds, also one that would wrap around.
        for count in [1000, usize::MAX - field("families_skipped") + 1, usize::MAX] {
            std::fs::write(
                private.join(VALIDATION.report),
                with("families_tried", count),
            )
            .unwrap();
            let err = sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).unwrap_err();
            assert!(err.contains("more families than this archive has"), "{err}");
        }
        // A report that lost its last program and one family: what it lists
        // still fits, and the practice set would start at the lost family.
        let mut short: serde_json::Value = serde_json::from_str(&validation).unwrap();
        short["programs"].as_array_mut().unwrap().pop();
        short["families_tried"] = (field("families_tried") - 1).into();
        std::fs::write(private.join(VALIDATION.report), format!("{short:#}\n")).unwrap();
        let err = sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).unwrap_err();
        assert!(err.contains("is not a whole set"), "{err}");
        // The same with a smaller size to match, and with the lost program's
        // place taken by a second copy of the one before it.
        let mut smaller = short.clone();
        smaller["size"] = 1.into();
        let mut doubled = short.clone();
        let first = doubled["programs"][0].clone();
        doubled["programs"].as_array_mut().unwrap().push(first);
        // And a whole report that lists one of its programs a second time,
        // with a size to match.
        let mut longer: serde_json::Value = serde_json::from_str(&validation).unwrap();
        let first = longer["programs"][0].clone();
        longer["programs"].as_array_mut().unwrap().push(first);
        longer["size"] = 3.into();
        for other in [&smaller, &doubled, &longer] {
            std::fs::write(private.join(VALIDATION.report), format!("{other:#}\n")).unwrap();
            let err = sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).unwrap_err();
            assert!(err.contains("is not a whole set"), "{err}");
        }
        assert!(!out.exists());
        std::fs::write(private.join(VALIDATION.report), &validation).unwrap();

        // Scratch space in the private directory is refused as well.
        std::fs::create_dir(private.join("tmp")).unwrap();
        let err = apart(&private.join("tmp"), &private).unwrap_err();
        assert!(err.contains("lies in the private directory"), "{err}");
        std::fs::remove_dir(private.join("tmp")).unwrap();
        assert!(apart(&scratch.join("codenet"), &private).is_ok());

        sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).unwrap();
        assert_eq!(listed(&private, TRANSFER.report), order[..2]);
        assert_eq!(listed(&private, VALIDATION.report), order[2..4]);
        assert_eq!(listed(&out, PRACTICE.report), order[4..]);
        let practice = files(&out);
        assert_eq!(
            practice.len(),
            2 + 2 * 3,
            "a notice, the report, the programs"
        );
        for name in &order[4..] {
            assert!(practice.contains_key(&format!("{name}.c")), "{name}");
        }
        let report: serde_json::Value =
            serde_json::from_str(&read(&out.join(PRACTICE.report)).unwrap()).unwrap();
        assert_eq!(
            report["families_skipped"],
            field("families_skipped") + field("families_tried")
        );
        // The private directory is as it was, file for file.
        assert_eq!(kept(), before);
        assert_eq!(eval::entries(&private).unwrap().len(), entries);
    }

    #[test]
    fn a_problem_that_moved_to_a_later_family_is_not_taken_again() {
        let scratch = eval::Scratch::new("codenet-drift-test").unwrap();
        let (tree, private) = (scratch.join("codenet"), scratch.join("private"));
        let out = scratch.join("practice");
        codenet(&tree);
        for name in ["p5", "p6", "p7", "p8", "p11", "p12"] {
            problem(&tree, name, true);
        }
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(private.join("seed"), "8\n").unwrap();
        let of = |set: Set, size| Set { size, ..set };
        sample(&tree, &private, of(TRANSFER, 7), None).unwrap();
        let order = listed(&private, TRANSFER.report);
        // Family p1 is the problems p1 and p2, and its program is p2's.
        let at = |name: &str| order.iter().position(|program| program == name).unwrap();
        let (first, later) = (at("g1_cn_p1"), at("g1_cn_p11"));
        assert!(
            first < 4 && later >= 4,
            "the seed puts p1 early and p11 late"
        );
        sample(&tree, &private, SMALL_TRANSFER, None).unwrap();
        sample(&tree, &private, SMALL_VALIDATION, None).unwrap();

        // Another archive lists p2 as identical to p11, not to p1. The family
        // names, their number and their order are as before, and p11's first
        // solution in the seeded order may now be the private program.
        let clusters = tree.join(CLUSTERS);
        std::fs::write(&clusters, "p11,p2\n").unwrap();
        let err = sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).unwrap_err();
        assert!(err.contains("another family than this archive"), "{err}");
        assert!(!out.exists());
        std::fs::write(&clusters, "p1,p2\n").unwrap();
        sample(&tree, &private, of(SMALL_PRACTICE, 3), Some(&out)).unwrap();
    }

    /// An archive of thirteen families with a program, both private sets and
    /// a first practice set of three programs after them in `first`, with the
    /// order of the families.
    struct Built {
        scratch: eval::Scratch,
        tree: PathBuf,
        private: PathBuf,
        first: PathBuf,
        order: Vec<String>,
    }

    fn built(name: &str) -> Built {
        let scratch = eval::Scratch::new(name).unwrap();
        let (tree, private) = (scratch.join("codenet"), scratch.join("private"));
        let first = scratch.join("first");
        codenet(&tree);
        for name in [
            "p5", "p6", "p7", "p8", "p11", "p12", "p13", "p14", "p15", "p16", "p17", "p18",
        ] {
            problem(&tree, name, true);
        }
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(private.join("seed"), "8\n").unwrap();
        sample(
            &tree,
            &private,
            Set {
                size: 13,
                ..TRANSFER
            },
            None,
        )
        .unwrap();
        let order = listed(&private, TRANSFER.report);
        assert_eq!(order.len(), 13);
        sample(&tree, &private, SMALL_TRANSFER, None).unwrap();
        sample(&tree, &private, SMALL_VALIDATION, None).unwrap();
        sample(&tree, &private, SMALL_PRACTICE, Some(&first)).unwrap();
        assert_eq!(listed(&first, PRACTICE.report), order[4..7]);
        Built {
            scratch,
            tree,
            private,
            first,
            order,
        }
    }

    /// A practice set that follows the practice sets in `dirs`.
    fn after(dirs: &[&PathBuf]) -> Set {
        let dirs = dirs.iter().map(|dir| dir.to_path_buf()).collect();
        Set {
            after: Vec::leak(dirs),
            ..SMALL_PRACTICE
        }
    }

    /// The report in `dir` as `near-copies --pool` leaves it when it deleted
    /// the programs at `lost`.
    fn scrubbed(dir: &Path, lost: &[usize]) {
        let path = dir.join(PRACTICE.report);
        let mut report: serde_json::Value = serde_json::from_str(&read(&path).unwrap()).unwrap();
        let programs = report["programs"].as_array_mut().unwrap();
        let taken = programs.len();
        let mut at = 0;
        programs.retain(|_| {
            at += 1;
            !lost.contains(&(at - 1))
        });
        report["taken"] = taken.into();
        write(&path, &format!("{report:#}\n")).unwrap();
    }

    fn report_of(dir: &Path) -> serde_json::Value {
        serde_json::from_str(&read(&dir.join(PRACTICE.report)).unwrap()).unwrap()
    }

    #[test]
    fn a_later_practice_set_follows_the_earlier_ones_also_after_their_cleaning() {
        let Built {
            scratch,
            tree,
            private,
            first,
            order,
        } = built("codenet-after-test");
        let (second, third) = (scratch.join("second"), scratch.join("third"));

        // After the first practice set's families, and so after the private
        // sets' as well.
        sample(&tree, &private, after(&[&first]), Some(&second)).unwrap();
        let taken = listed(&second, PRACTICE.report);
        assert_eq!(taken, order[7..10]);
        for earlier in [
            listed(&private, TRANSFER.report),
            listed(&private, VALIDATION.report),
            listed(&first, PRACTICE.report),
        ] {
            assert!(taken.iter().all(|name| !earlier.contains(name)));
        }
        assert_eq!(report_of(&second)["families_skipped"], 7);
        let whole = files(&second);
        std::fs::remove_dir_all(&second).unwrap();

        // The same after the cleaning deleted the first set's first program
        // and the one of the last family it tried.
        scrubbed(&first, &[0, 2]);
        assert_eq!(listed(&first, PRACTICE.report), order[5..6]);
        sample(&tree, &private, after(&[&first]), Some(&second)).unwrap();
        assert_eq!(files(&second), whole);

        // Never into an earlier practice set.
        let err = sample(&tree, &private, after(&[&first]), Some(&first)).unwrap_err();
        assert!(err.contains("exists already"), "{err}");

        // A third set follows both, in the order they were built.
        scrubbed(&second, &[1]);
        let err = sample(&tree, &private, after(&[&second, &first]), Some(&third)).unwrap_err();
        assert!(err.contains("does not fit the order"), "{err}");
        assert!(!third.exists());
        sample(&tree, &private, after(&[&first, &second]), Some(&third)).unwrap();
        assert_eq!(listed(&third, PRACTICE.report), order[10..13]);
        assert_eq!(report_of(&third)["families_skipped"], 10);
    }

    #[test]
    fn an_earlier_practice_set_that_does_not_fit_or_may_be_private_is_refused() {
        let Built {
            scratch,
            tree,
            private,
            first,
            order,
        } = built("codenet-after-refused-test");
        let out = scratch.join("second");
        scrubbed(&first, &[2]);
        let report = report_of(&first);
        let refused = |after: Set, what: &str| {
            let err = sample(&tree, &private, after, Some(&out)).unwrap_err();
            assert!(err.contains(what), "{err}");
            assert!(!out.exists());
            err
        };
        let with = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut other = report.clone();
            change(&mut other);
            write(&first.join(PRACTICE.report), &format!("{other:#}\n")).unwrap();
        };

        // Not where the private sets stopped.
        for skipped in [3, 5] {
            with(&|report| report["families_skipped"] = skipped.into());
            refused(after(&[&first]), "does not fit the order");
        }
        // A program of a family after those it tried, with its source.
        let later = family_of(&order[7]).to_owned();
        with(&|report| {
            report["programs"][0]["name"] = format!("g1_cn_{later}").into();
            report["programs"][0]["source"] = format!("{later}/s{later}").into();
        });
        refused(after(&[&first]), "does not fit the order");
        // From another archive.
        with(&|report| report["families"] = 14.into());
        let err = refused(after(&[&first]), "counts other families");
        assert!(err.contains(&first.display().to_string()), "{err}");
        with(&|_| {});

        // Not from the private directory, by its path or through a link.
        let inside = private.join("first");
        std::fs::create_dir(&inside).unwrap();
        std::fs::copy(first.join(PRACTICE.report), inside.join(PRACTICE.report)).unwrap();
        refused(after(&[&inside]), "lies in the private directory");
        for link in [
            |from: &Path, to: &Path| std::os::unix::fs::symlink(from, to),
            |from: &Path, to: &Path| std::fs::hard_link(from, to),
        ] {
            let linked = scratch.join("linked");
            std::fs::create_dir(&linked).unwrap();
            link(&first.join(PRACTICE.report), &linked.join(PRACTICE.report)).unwrap();
            refused(after(&[&linked]), "no plain file of its own");
            std::fs::remove_dir_all(&linked).unwrap();
        }

        // One that tried no family fits wherever it stands, also twice.
        with(&|report| {
            report["families_tried"] = 0.into();
            report["programs"] = serde_json::json!([]);
        });
        refused(after(&[&first]), "tried no families");
        refused(after(&[&first, &first]), "tried no families");

        // Not into an earlier practice set, which a driver may read already,
        // by its path, through `..` or through a link.
        with(&|_| {});
        let link = scratch.join("link");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        for out in [
            first.join("second"),
            first.join("../first/second"),
            link.join("second"),
        ] {
            let err = sample(&tree, &private, after(&[&first]), Some(&out)).unwrap_err();
            assert!(err.contains("lies in an earlier practice set"), "{err}");
            assert!(!out.exists());
        }
        // Nor the scratch directory.
        let temp = first.join("tmp");
        std::fs::create_dir(&temp).unwrap();
        for temp in [&temp, &link.join("tmp"), &first] {
            let err = clear_of(&out, temp, after(&[&first]).after).unwrap_err();
            assert!(err.contains("lies in an earlier practice set"), "{err}");
        }
        assert!(clear_of(&out, &scratch, after(&[&first]).after).is_ok());
        std::fs::remove_dir(&temp).unwrap();

        // A cleaned report that has no program left still says where it
        // stopped.
        with(&|report| report["programs"] = serde_json::json!([]));
        sample(&tree, &private, after(&[&first]), Some(&out)).unwrap();
        assert_eq!(listed(&out, PRACTICE.report), order[7..10]);
        std::fs::remove_dir_all(&out).unwrap();

        // It need not list its last family, also where its size says that it
        // holds every program it took.
        with(&|report| report["size"] = 2.into());
        sample(&tree, &private, after(&[&first]), Some(&out)).unwrap();
        assert_eq!(listed(&out, PRACTICE.report), order[7..10]);
    }

    #[test]
    fn only_a_practice_set_follows_earlier_practice_sets() {
        let args = |args: &str| -> Vec<PathBuf> { args.split(' ').map(PathBuf::from).collect() };
        let parsed = |line: &str| parse(&args(line)).map(|(_, _, set, _)| set.after.to_vec());
        assert_eq!(parsed("c p --practice o"), Some(Vec::new()));
        assert_eq!(
            parsed("c p --practice o --after a --after b"),
            Some(vec![PathBuf::from("a"), PathBuf::from("b")])
        );
        for wrong in [
            "c p --after a",
            "c p --validation --after a",
            "c p --after a --practice o",
            "c p --practice o --after",
            "c p --practice o --after --b",
            "c p --practice o a",
            "c p --practice o --after ",
            "c p --practice o --after a --after ",
            "c p --practice  --after a",
            "c p --practice ",
        ] {
            assert!(parsed(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn an_earlier_report_is_read_only_as_a_plain_file_of_its_own() {
        let scratch = eval::Scratch::new("codenet-plain-test").unwrap();
        let (plain, linked, hard) = (
            scratch.join("plain"),
            scratch.join("linked"),
            scratch.join("hard"),
        );
        write(&plain, "{}\n").unwrap();
        assert_eq!(read_plain(&plain).unwrap(), "{}\n");
        std::os::unix::fs::symlink(&plain, &linked).unwrap();
        let err = read_plain(&linked).unwrap_err();
        assert!(err.contains("no plain file of its own"), "{err}");
        std::fs::hard_link(&plain, &hard).unwrap();
        for path in [&plain, &hard] {
            let err = read_plain(path).unwrap_err();
            assert!(err.contains("no plain file of its own"), "{err}");
        }

        // A FIFO is refused without waiting for a writer.
        let fifo = scratch.join("fifo");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(read_plain(&fifo)));
        let read = receive
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("reading a FIFO waits for a writer");
        let err = read.unwrap_err();
        assert!(err.contains("no plain file of its own"), "{err}");
    }

    #[test]
    fn an_earlier_directory_is_resolved_once() {
        let scratch = eval::Scratch::new("codenet-resolved-test").unwrap();
        let (private, first, other) = (
            scratch.join("private"),
            scratch.join("first"),
            scratch.join("other"),
        );
        for (dir, text) in [(&first, "first\n"), (&other, "other\n")] {
            std::fs::create_dir_all(dir).unwrap();
            write(&dir.join(PRACTICE.report), text).unwrap();
        }
        std::fs::create_dir_all(&private).unwrap();
        let link = scratch.join("link");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        let after = resolved(std::slice::from_ref(&link), &private).unwrap();
        // The link now leads elsewhere; what was resolved does not.
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&other, &link).unwrap();
        let report = after[0].join(PRACTICE.report);
        assert_eq!(read_plain(&report).unwrap(), "first\n");
        // Resolved, it is checked against the private directory as well.
        std::os::unix::fs::symlink(&private, scratch.join("hidden")).unwrap();
        let err = resolved(&[scratch.join("hidden")], &private).unwrap_err();
        assert!(err.contains("lies in the private directory"), "{err}");
    }
}
