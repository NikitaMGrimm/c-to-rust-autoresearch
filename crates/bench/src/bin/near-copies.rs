//! Marks private programs that nearly repeat a development program. A rule
//! learned on the development program passes such a twin almost for free, so
//! private results are reported with and without them. For a practice pool,
//! which a driver reads, it removes the pool's programs that nearly repeat a
//! private one instead. Where a driver has read a pool already, it marks the
//! programs of a later private set that nearly repeat one of the pool's.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: near-copies PRIVATE_DIR [SET [--read POOL_DIR]]\n\
     \x20      near-copies PRIVATE_DIR --pool POOL_DIR\n\
     Writes PRIVATE_DIR/near-copies.json and prints counts only; with SET, for\n\
     that set alone, which leaves the sealed sets closed and the other sets'\n\
     entries as they are. With --read it writes PRIVATE_DIR/near-copies-pool.json\n\
     instead: the programs of SET that nearly repeat one in POOL_DIR, a pool\n\
     that was read before SET existed. With --pool it writes nothing there: it\n\
     deletes the programs in POOL_DIR that nearly repeat a private program or\n\
     share a private program's name, and takes them out of the report of a\n\
     practice set from CodeNet.";
/// Jaccard similarity of token 4-grams from which a private program counts as
/// a near copy of its closest development program. The TRACTOR sets have no
/// scores between 0.41 and 0.53.
const THRESHOLD: f64 = 0.5;
const SHINGLE: usize = 4;
/// The private sets from TRACTOR; those from CodeNet come after them.
const SETS: [&str; 2] = ["validation", "held-out"];

type Shingles = BTreeSet<Vec<String>>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.as_slice() {
        [private] => mark(Path::new(private), None, None),
        [private, flag, pool] if flag == "--pool" && !pool.starts_with('-') => {
            clean(Path::new(private), Path::new(pool))
        }
        [private, set] if !set.starts_with('-') => mark(Path::new(private), Some(set), None),
        [private, set, flag, pool]
            if flag == "--read" && !set.starts_with('-') && !pool.starts_with('-') =>
        {
            mark(Path::new(private), Some(set), Some(Path::new(pool)))
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

/// The private sets of `private`: a set from CodeNet only when there is one.
fn private_sets(private: &Path) -> Vec<&'static str> {
    let codenet = bench::CODENET_SETS
        .into_iter()
        .filter(|set| private.join(set).is_dir());
    SETS.into_iter().chain(codenet).collect()
}

/// Marks the programs of every private set, or of `only` one, that nearly
/// repeat a program a driver may read: a development program, or one of
/// `pool`. A file that holds other sets keeps their entries.
fn mark(private: &Path, only: Option<&str>, pool: Option<&Path>) -> Result<(), String> {
    let (file, source, seen) = match pool {
        Some(pool) => {
            let (_, pool) = apart(private, pool)?;
            ("near-copies-pool.json", "pool", shingled(&pool)?)
        }
        None => ("near-copies.json", "dev", shingled(&eval::dev_dir())?),
    };
    let path = private.join(file);
    let mut marked = serde_json::Map::new();
    // The other sets may be sealed, so their entries stay as they are.
    if let Some(only) = only {
        if !private_sets(private).contains(&only) {
            return Err(format!("{} has no set {only}", private.display()));
        }
        let unread = |err: String| format!("cannot read {}: {err}", path.display());
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let json: serde_json::Value =
                    serde_json::from_str(&text).map_err(|err| unread(err.to_string()))?;
                marked = json["sets"]
                    .as_object()
                    .cloned()
                    .ok_or_else(|| unread("it lists no sets".to_owned()))?;
            }
            Err(err) if pool.is_some() && err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(unread(err.to_string())),
        }
        // The gate takes a file without the TRACTOR sets for an old one.
        if pool.is_none() && SETS.iter().any(|set| !marked.contains_key(*set)) {
            return Err(format!(
                "{} does not list the TRACTOR sets; run the tool on all sets first",
                path.display()
            ));
        }
    }
    for set in private_sets(private) {
        if only.is_some_and(|only| only != set) {
            continue;
        }
        let programs = shingled(&private.join(set))?;
        let mut copies = BTreeMap::new();
        for (name, shingles) in &programs {
            let closest = seen
                .iter()
                .map(|(seen_name, seen_shingles)| (similarity(shingles, seen_shingles), seen_name))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((score, seen_name)) = closest
                && score >= THRESHOLD
            {
                let score = (score * 100.0).round() / 100.0;
                copies.insert(
                    name.clone(),
                    serde_json::json!({source: seen_name, "similarity": score}),
                );
            }
        }
        let of = if pool.is_some() { "of the pool, " } else { "" };
        println!("{set}: {of}{} of {} programs", copies.len(), programs.len());
        marked.insert(set.to_owned(), serde_json::json!(copies));
    }
    let json = serde_json::json!({"threshold": THRESHOLD, "sets": marked});
    std::fs::write(&path, format!("{json:#}\n"))
        .map_err(|err| format!("cannot write {}: {err}", path.display()))
}

/// Deletes the programs in `pool` that nearly repeat a program of a private
/// set, or have the name of one or of a variant, which the audit of a
/// transcript would take for the private program. It says how many, not
/// which, also where it fails: an error names no private program and no
/// program that it deleted or was about to.
fn clean(private: &Path, pool: &Path) -> Result<(), String> {
    // The programs of a private set would repeat themselves and be deleted.
    let (private, pool) = apart(private, pool)?;
    let unread = |_| "cannot read a private set; is it sealed?".to_owned();
    let mut sets = Vec::new();
    let mut names = BTreeSet::new();
    for set in private_sets(&private) {
        let programs = shingled(&private.join(set)).map_err(unread)?;
        if programs.is_empty() {
            return Err(format!("the private set {set} has no programs"));
        }
        names.extend(programs.keys().cloned());
        sets.extend(programs.into_values());
    }
    let variants = private.join("variants");
    if variants.is_dir() {
        for dir in eval::entries(&variants).map_err(unread)? {
            if dir.is_dir() {
                names.extend(shingled(&dir).map_err(unread)?.into_keys());
            }
        }
    }
    // A pool program's name may be a private one.
    let programs = shingled(&pool).map_err(|_| "cannot read a pool program".to_owned())?;
    // Read before anything is deleted, so that a report that cannot be
    // cleaned stops the run while the set is whole.
    let report = practice_report(&pool)?;
    let (mut copies, mut named) = (0, 0);
    let mut deleted = BTreeSet::new();
    for (name, shingles) in &programs {
        let copy = sets
            .iter()
            .any(|other| similarity(shingles, other) >= THRESHOLD);
        if !copy && !names.contains(name) {
            continue;
        }
        *if copy { &mut copies } else { &mut named } += 1;
        deleted.insert(name.as_str());
        // The program last, so that a failure leaves it with its files.
        for extension in [eval::FUZZ_EXTENSION, "json", "c"] {
            match std::fs::remove_file(pool.join(name).with_extension(extension)) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!(
                        "cannot delete a file of a pool program: {}",
                        err.kind()
                    ));
                }
                _ => {}
            }
        }
    }
    if let Some(report) = report {
        let left = programs
            .keys()
            .filter(|name| !deleted.contains(name.as_str()));
        scrub(&pool, report, &left.map(String::as_str).collect())?;
    }
    println!(
        "pool: deleted {copies} near-copies of private programs and {named} with a private name, of {} programs",
        programs.len()
    );
    Ok(())
}

/// The report that `codenet --practice` wrote into its set, if there is one.
/// It must be a plain file of its own: through a link the cleaning would
/// read, and write back, a report of the private directory.
fn practice_report(pool: &Path) -> Result<Option<serde_json::Value>, String> {
    use std::os::unix::fs::MetadataExt;
    let path = pool.join(bench::PRACTICE_REPORT);
    let unread = || "cannot read the practice set's report".to_owned();
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unread()),
    };
    if !metadata.file_type().is_file() || metadata.nlink() != 1 {
        return Err("the practice set's report is no plain file of its own".to_owned());
    }
    let text = std::fs::read_to_string(&path).map_err(|_| unread())?;
    let report: serde_json::Value = serde_json::from_str(&text).map_err(|_| unread())?;
    if !report["programs"].is_array() {
        return Err(unread());
    }
    Ok(Some(report))
}

/// Writes the practice set's report with only the programs that are `left`,
/// and notes how many it had taken. The report names every program taken and
/// its source; without this a reader of the set would learn which programs
/// nearly repeat a private one. It goes by what is left, not by what this run
/// deleted, so that a run after one that stopped early cleans up for both.
fn scrub(pool: &Path, mut report: serde_json::Value, left: &BTreeSet<&str>) -> Result<(), String> {
    let unwritten = |_| "cannot write the practice set's report".to_owned();
    if let Some(programs) = report["programs"].as_array_mut() {
        let taken = programs.len();
        programs.retain(|program| {
            program["name"]
                .as_str()
                .is_some_and(|name| left.contains(name))
        });
        if report.get("taken").is_none() {
            report["taken"] = taken.into();
        }
    }
    // In one step, so that a failure leaves the old report or the new one.
    // The new one is written to a file that this run creates: a name that
    // exists is passed over, since it could be a link to a private report or
    // what a run that stopped left behind.
    let mut number = 0u32;
    let (new, mut file) = loop {
        let new = pool.join(format!(".{}.new.{number}", bench::PRACTICE_REPORT));
        match std::fs::File::create_new(&new) {
            Ok(file) => break (new, file),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(err) => return Err(unwritten(err)),
        }
    };
    file.write_all(format!("{report:#}\n").as_bytes())
        .map_err(unwritten)?;
    drop(file);
    std::fs::rename(&new, pool.join(bench::PRACTICE_REPORT)).map_err(unwritten)
}

/// Both directories as they are on disk, where neither holds the other: a
/// private set is no pool, by its own path or by a link to it.
fn apart(private: &Path, pool: &Path) -> Result<(PathBuf, PathBuf), String> {
    let real = |dir: &Path| {
        dir.canonicalize()
            .map_err(|err| format!("cannot open {}: {err}", dir.display()))
    };
    let (private, pool) = (real(private)?, real(pool)?);
    if pool.starts_with(&private) || private.starts_with(&pool) {
        return Err("the pool and the private directory must lie apart".to_owned());
    }
    Ok((private, pool))
}

fn shingled(dir: &Path) -> Result<BTreeMap<String, Shingles>, String> {
    eval::c_programs(dir)?
        .iter()
        .map(|path| {
            let source = std::fs::read(path)
                .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            Ok((
                name.into_owned(),
                shingles(&String::from_utf8_lossy(&source)),
            ))
        })
        .collect()
}

/// The shingles of a program's own code: the `main` intake generates for a
/// library test case is the same in every such program, so it is left out.
fn shingles(source: &str) -> Shingles {
    let source = source
        .split(bench::GENERATED_MAIN)
        .next()
        .unwrap_or_default();
    tokens(source)
        .windows(SHINGLE)
        .map(<[String]>::to_vec)
        .collect()
}

fn similarity(a: &Shingles, b: &Shingles) -> f64 {
    let union = a.union(b).count().max(1);
    a.intersection(b).count() as f64 / union as f64
}

/// Identifiers, digit runs and single other characters, without comments.
/// Strings are not special: the measure only compares programs.
fn tokens(source: &str) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let rest = &chars[i..];
        let end = if rest.starts_with(&['/', '*']) {
            let close = rest[2..].windows(2).position(|pair| pair == ['*', '/']);
            i + close.map_or(rest.len(), |at| at + 4)
        } else if rest.starts_with(&['/', '/']) {
            i + rest.iter().position(|&c| c == '\n').unwrap_or(rest.len())
        } else if chars[i].is_whitespace() {
            i + 1
        } else {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            let len = if chars[i].is_alphabetic() || chars[i] == '_' {
                rest.iter().position(|&c| !word(c)).unwrap_or(rest.len())
            } else if chars[i].is_ascii_digit() {
                rest.iter()
                    .position(|c| !c.is_ascii_digit())
                    .unwrap_or(rest.len())
            } else {
                1
            };
            tokens.push(rest[..len].iter().collect());
            i + len
        };
        i = end;
    }
    tokens
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn comments_are_skipped_and_numbers_split_from_suffixes() {
        let source = "int a1 = 10u; /* x * y */ b // c\n+= 2;";
        let expected = ["int", "a1", "=", "10", "u", ";", "b", "+", "=", "2", ";"];
        assert_eq!(tokens(source), expected);
        assert_eq!(tokens("a /* unclosed"), ["a"]);
    }

    #[test]
    fn similarity_is_one_for_copies_and_zero_for_unrelated_programs() {
        let program = shingles("int main(void) { return f(1) + 2; }");
        let same_with_comment = shingles("int main(void) { /* x */ return f(1) + 2; }");
        let other = shingles("while (x < y) x++ ; do_something ( x ) ;");
        assert_eq!(similarity(&program, &same_with_comment), 1.0);
        assert_eq!(similarity(&program, &other), 0.0);
        assert!(similarity(&shingles("a"), &shingles("a")) == 0.0);
    }

    #[test]
    fn a_pool_loses_what_repeats_a_private_program_and_nothing_is_written() {
        let scratch = eval::Scratch::new("near-copies").unwrap();
        let (private, pool) = (scratch.join("private"), scratch.join("pool"));
        let program = "int main(void) { int total = 0; for (int i = 0; i < 9; i++) total += i * i; return total; }";
        let other = "#include <stdio.h>\nint main(void) { puts(\"a b c d e f g h\"); return 0; }";
        let write = |path: PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(private.join("validation/g1_secret.c"), program);
        write(private.join("held-out/g1_other.c"), "int f(void);");
        write(
            private.join("variants/held-out/g1_other__r.c"),
            "int g(void);",
        );
        write(
            pool.join("g1_p_copy.c"),
            &format!("// from elsewhere\n{program}"),
        );
        write(pool.join("g1_p_copy.json"), "{}");
        write(pool.join("g1_p_new.c"), other);
        write(pool.join("g1_other__r.c"), other);
        let listed = |name: &str| serde_json::json!({"name": name, "source": "p1/s1"});
        // g1_p_gone stands for a program that an earlier run deleted before
        // it stopped: its files are gone and the report still names it.
        let programs = ["g1_p_copy", "g1_p_new", "g1_other__r", "g1_p_gone"].map(listed);
        let report = serde_json::json!({ "programs": programs });
        write(pool.join(bench::PRACTICE_REPORT), &report.to_string());
        // The names the new report would be written to first are taken, by
        // links to a private file: it is written beside them.
        let secret = private.join("codenet.json");
        let private_report = serde_json::json!({ "programs": [listed("g1_secret")] }).to_string();
        write(secret.clone(), &private_report);
        let staged = |number: u32| pool.join(format!(".{}.new.{number}", bench::PRACTICE_REPORT));
        std::os::unix::fs::symlink(&secret, staged(0)).unwrap();
        std::fs::hard_link(&secret, staged(1)).unwrap();
        clean(&private, &pool).unwrap();
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), private_report);
        assert!(staged(0).is_symlink() && staged(1).exists() && !staged(2).exists());
        std::fs::remove_file(staged(0)).unwrap();
        std::fs::remove_file(staged(1)).unwrap();
        let left: Vec<_> = eval::entries(&pool)
            .unwrap()
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, [bench::PRACTICE_REPORT, "g1_p_new.c"]);
        // The report no longer names what was deleted, and says how many
        // programs there were.
        let report: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(pool.join(bench::PRACTICE_REPORT)).unwrap(),
        )
        .unwrap();
        assert_eq!(report["programs"], serde_json::json!([listed("g1_p_new")]));
        assert_eq!(report["taken"], 4);
        // A report that is a link, by name or by a second name for the same
        // file, could be a private report: nothing is deleted or written.
        let kept = std::fs::read(pool.join(bench::PRACTICE_REPORT)).unwrap();
        write(pool.join("g1_p_copy.c"), program);
        let linked = pool.join(bench::PRACTICE_REPORT);
        for by_name in [true, false] {
            std::fs::remove_file(&linked).unwrap();
            if by_name {
                std::os::unix::fs::symlink(&secret, &linked).unwrap();
            } else {
                std::fs::hard_link(&secret, &linked).unwrap();
            }
            let error = clean(&private, &pool).unwrap_err();
            assert!(error.contains("no plain file of its own"), "{error}");
            assert!(pool.join("g1_p_copy.c").exists());
            assert!(
                std::fs::read_to_string(&secret)
                    .unwrap()
                    .contains("g1_secret")
            );
        }
        std::fs::remove_file(pool.join(bench::PRACTICE_REPORT)).unwrap();
        std::fs::remove_file(&secret).unwrap();
        std::fs::remove_file(pool.join("g1_p_copy.c")).unwrap();
        std::fs::write(pool.join(bench::PRACTICE_REPORT), kept).unwrap();
        assert!(!private.join("near-copies.json").exists());
        assert!(clean(&scratch.join("nothing"), &pool).is_err());

        // A private set is no pool, by its own path or by a link to it.
        let link = scratch.join("link");
        std::os::unix::fs::symlink(private.join("validation"), &link).unwrap();
        for inside in [private.join("validation"), link, scratch.to_path_buf()] {
            assert!(clean(&private, &inside).is_err(), "{}", inside.display());
        }
        assert!(private.join("validation/g1_secret.c").exists());
        // Without a set to compare with, nothing is deleted, and a file that
        // cannot be deleted is not named.
        write(pool.join("g1_p_copy.c"), program);
        std::fs::create_dir(pool.join("g1_p_copy.json")).unwrap();
        let error = clean(&private, &pool).unwrap_err();
        assert!(
            !error.contains("copy") && !error.contains("secret"),
            "{error}"
        );
        assert!(pool.join("g1_p_copy.c").exists());
        std::fs::remove_dir(pool.join("g1_p_copy.json")).unwrap();
        std::fs::create_dir(pool.join("g1_secret.c")).unwrap();
        let error = clean(&private, &pool).unwrap_err();
        assert!(!error.contains("secret"), "{error}");
        std::fs::remove_dir(pool.join("g1_secret.c")).unwrap();
        std::fs::remove_dir_all(private.join("held-out")).unwrap();
        let error = clean(&private, &pool).unwrap_err();
        assert!(!error.contains("secret"), "{error}");
        assert!(pool.join("g1_p_copy.c").exists());
    }

    #[test]
    fn a_generated_main_does_not_count() {
        let main = format!(
            "\n{}\nint main(int argc, char *argv[]) {{ return f(argc); }}\n",
            bench::GENERATED_MAIN
        );
        let one = shingles(&format!("int f(int x) {{ return x + 1; }}{main}"));
        let other = shingles(&format!("while (y < z) y--;{main}"));
        assert_eq!(similarity(&one, &other), 0.0);
    }

    #[test]
    fn one_set_is_marked_without_the_others() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = eval::Scratch::new("near-copies-one-set").unwrap();
        let (private, pool) = (scratch.join("private"), scratch.join("pool"));
        let program = "int main(void) { int total = 0; for (int i = 0; i < 9; i++) total += i * i; return total; }";
        let write = |path: PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let set = bench::CODENET_SETS[1];
        write(private.join(set).join("g1_cn_p1.c"), program);
        write(private.join(set).join("g1_cn_p2.c"), "int f(void);");
        write(private.join("validation/g1_a.c"), "int g(void);");
        write(private.join("held-out/g1_b.c"), "int h(void);");
        write(
            pool.join("g1_p_read.c"),
            &format!("// read before\n{program}"),
        );
        let marks = |file: &str| -> serde_json::Value {
            let text = std::fs::read_to_string(private.join(file)).unwrap();
            serde_json::from_str(&text).unwrap()
        };

        // All sets: the new one is among them.
        mark(&private, None, None).unwrap();
        let all = marks("near-copies.json");
        let sets: Vec<&String> = all["sets"].as_object().unwrap().keys().collect();
        assert_eq!(sets, ["held-out", "validation", set]);

        // One set: a sealed set is not read and keeps its entry. The gate
        // reads a file without the TRACTOR sets as an old one, so such a
        // file is not added to.
        let seal = |mode| {
            let held_out = private.join("held-out");
            std::fs::set_permissions(held_out, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        seal(0o000);
        let near = private.join("near-copies.json");
        let before = r#"{"threshold": 0.5, "sets": {"validation": {"g1_a": {"dev": "g1_b", "similarity": 0.9}}, "held-out": {"g1_b": {}}}}"#;
        for unfit in [r#"{"sets": {"validation": {}}}"#, r#"{"sets": 1}"#, "{"] {
            std::fs::write(&near, unfit).unwrap();
            assert!(mark(&private, Some(set), None).is_err(), "{unfit}");
            assert_eq!(std::fs::read_to_string(&near).unwrap(), unfit);
        }
        std::fs::remove_file(&near).unwrap();
        assert!(mark(&private, Some(set), None).is_err());
        std::fs::write(&near, before).unwrap();
        mark(&private, Some(set), None).unwrap();
        let marked = marks("near-copies.json");
        let before: serde_json::Value = serde_json::from_str(before).unwrap();
        assert_eq!(marked["sets"]["validation"], before["sets"]["validation"]);
        assert_eq!(marked["sets"]["held-out"], before["sets"]["held-out"]);
        assert_eq!(marked["sets"][set], serde_json::json!({}));

        // A pool that was read keeps its programs and is named in a file of
        // its own, which keeps what it says of other sets.
        mark(&private, Some(set), Some(&pool)).unwrap();
        assert_eq!(marks("near-copies.json"), marked);
        let copy = serde_json::json!({"g1_cn_p1": {"pool": "g1_p_read", "similarity": 1.0}});
        assert_eq!(
            marks("near-copies-pool.json")["sets"],
            serde_json::json!({set: copy})
        );
        let other = serde_json::json!({"sets": {"validation": {"g1_a": {}}}});
        std::fs::write(private.join("near-copies-pool.json"), other.to_string()).unwrap();
        mark(&private, Some(set), Some(&pool)).unwrap();
        assert_eq!(
            marks("near-copies-pool.json")["sets"],
            serde_json::json!({"validation": {"g1_a": {}}, set: copy})
        );
        assert!(pool.join("g1_p_read.c").exists());
        assert!(private.join(set).join("g1_cn_p1.c").exists());
        // A private set is no pool.
        assert!(mark(&private, Some(set), Some(&private.join("validation"))).is_err());

        // A pool that is still to be read loses what repeats the new set.
        seal(0o755);
        clean(&private, &pool).unwrap();
        assert!(!pool.join("g1_p_read.c").exists());
    }
}
