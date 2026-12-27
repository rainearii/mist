//! Which package shaders may run. A shader is code from a package on the
//! graphics card, so the page gets its source only after the person allowed
//! that exact text. The answers live outside the profile, and no script
//! function can give one.
use crate::{art::Art, storage};
use mud_core::map::models::MAX_FILES;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::Path,
};

const FILE: &str = "allowed.json";
const MAX_RECORD: usize = 1024 * 1024;
/// Versions remembered for one package.
const MAX_DIGESTS: usize = 64;

/// Allowed digests by package. An empty list means the person said no, which
/// also covers the package's later shaders.
type Record = BTreeMap<String, Vec<String>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    paths: Vec<String>,
    decision: Option<Decision>,
}

/// Names what the person was shown, so a package updated meanwhile is asked
/// about again.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    package: String,
    allow: bool,
    digests: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Ask,
    Allowed,
    Denied,
}

#[derive(Debug, Serialize)]
pub struct Entry {
    path: String,
    package: String,
    digest: String,
    state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}

/// What the page may know about these shaders. Files that no installed
/// package brought are left out.
pub fn answer(art: &Art, dir: &Path, request: Request) -> io::Result<Vec<Entry>> {
    if request.paths.len() > MAX_FILES {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut entries: Vec<_> = request
        .paths
        .into_iter()
        .filter_map(|path| {
            let shader = art.shader(&path)?;
            Some(Entry {
                path,
                package: shader.package,
                digest: shader.digest,
                state: State::Ask,
                source: Some(shader.source),
            })
        })
        .collect();
    let record = match request.decision {
        Some(decision) => decide(dir, decision, &entries)?,
        None => load(dir)?,
    };
    for entry in &mut entries {
        entry.state = match record.get(&entry.package) {
            Some(allowed) if allowed.is_empty() => State::Denied,
            Some(allowed) if allowed.contains(&entry.digest) => State::Allowed,
            _ => State::Ask,
        };
        if entry.state != State::Allowed {
            entry.source = None;
        }
    }
    Ok(entries)
}

/// A damaged record allows nothing, and the next answer replaces it.
fn load(dir: &Path) -> io::Result<Record> {
    let data = storage::read(&dir.join(FILE), MAX_RECORD)?.unwrap_or_default();
    Ok(serde_json::from_slice(&data).unwrap_or_default())
}

fn decide(dir: &Path, decision: Decision, entries: &[Entry]) -> io::Result<Record> {
    let shown = |digest: &String| {
        entries
            .iter()
            .any(|entry| entry.package == decision.package && entry.digest == *digest)
    };
    if decision.digests.is_empty() || !decision.digests.iter().all(shown) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Another window may be answering for another package.
    let lock = storage::regular(&dir.join("lock"), true)?;
    #[cfg(not(target_os = "emscripten"))]
    lock.lock()?;
    let mut record = load(dir)?;
    let allowed = record.entry(decision.package).or_default();
    if decision.allow {
        for digest in decision.digests {
            if !allowed.contains(&digest) {
                allowed.push(digest);
            }
        }
        allowed.drain(..allowed.len().saturating_sub(MAX_DIGESTS));
    } else {
        allowed.clear();
    }
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    staged.write_all(&serde_json::to_vec_pretty(&record)?)?;
    staged.as_file().sync_all()?;
    staged.persist(dir.join(FILE))?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SEA: &str = "void room(inout vec3 color,inout vec3 glow,vec3 at,vec3 normal,float time){color.b=1.;}";

    fn package(name: &str, files: &[(&str, &str)]) -> mud_package::Package {
        let mut package = mud_package::Package {
            name: name.into(),
            ..Default::default()
        };
        for (file, data) in files {
            package.files.insert((*file).into(), data.as_bytes().to_vec());
        }
        package
    }

    fn ask(
        art: &Art,
        dir: &Path,
        paths: &[&str],
        decision: Option<(&str, bool, Vec<String>)>,
    ) -> io::Result<Vec<Entry>> {
        answer(
            art,
            dir,
            Request {
                paths: paths.iter().map(|path| (*path).into()).collect(),
                decision: decision.map(|(package, allow, digests)| Decision {
                    package: package.into(),
                    allow,
                    digests,
                }),
            },
        )
    }

    #[test]
    fn source_needs_an_answer_for_that_exact_text() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let art = Art::new("/games/profile".as_ref());
        art.mount(&package("Sea", &[("sea.frag", SEA), ("fx/foam.frag", "//foam")]));
        art.mount(&package("Fire", &[("fire.frag", SEA)]));
        let paths = ["Sea/sea.frag", "Fire/fire.frag", "Sea/none.frag"];
        let look = |decision| ask(&art, dir, &paths, decision);

        let first = look(None).unwrap();
        assert_eq!(first.len(), 2, "a missing file is left out");
        assert!(first.iter().all(|e| e.state == State::Ask && e.source.is_none()));
        let digest = first[0].digest.clone();

        // An answer must name something that was shown for that package.
        for (package, digests) in [
            ("Sea", vec![]),
            ("Sea", vec!["0".repeat(64)]),
            ("Other", vec![digest.clone()]),
        ] {
            for allow in [true, false] {
                assert!(look(Some((package, allow, digests.clone()))).is_err());
            }
        }
        assert!(!dir.join(FILE).exists());

        // The same text in another package is a separate answer.
        let allowed = look(Some(("Sea", true, vec![digest.clone()]))).unwrap();
        assert_eq!(
            (allowed[0].state, allowed[0].source.as_deref()),
            (State::Allowed, Some(SEA))
        );
        assert_eq!((allowed[1].state, &allowed[1].source), (State::Ask, &None));
        assert_eq!(look(None).unwrap()[0].state, State::Allowed, "remembered");
        // So is another shader of an allowed package.
        assert_eq!(
            ask(&art, dir, &["Sea/fx/foam.frag"], None).unwrap()[0].state,
            State::Ask
        );

        // A changed shader asks again; the old one is still allowed.
        art.mount(&package("Sea", &[("sea.frag", "//new")]));
        let changed = look(None).unwrap();
        assert_eq!((changed[0].state, &changed[0].source), (State::Ask, &None));
        assert!(
            look(Some(("Sea", true, vec![digest]))).is_err(),
            "not what is installed now"
        );

        // No covers later versions too, until the person changes it.
        let denied = look(Some(("Sea", false, vec![changed[0].digest.clone()]))).unwrap();
        assert_eq!((denied[0].state, &denied[0].source), (State::Denied, &None));
        art.mount(&package("Sea", &[("sea.frag", SEA)]));
        let still = look(None).unwrap();
        assert_eq!(still[0].state, State::Denied);
        let again = look(Some(("Sea", true, vec![still[0].digest.clone()]))).unwrap();
        assert_eq!(again[0].state, State::Allowed);

        art.unmount("Sea");
        assert_eq!(look(None).unwrap().len(), 1);
        assert!(ask(&art, dir, &["x/y.frag"; MAX_FILES + 1], None).is_err());
    }

    #[test]
    fn a_damaged_or_linked_record_allows_nothing() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let art = Art::new("/games/profile".as_ref());
        art.mount(&package("Sea", &[("sea.frag", SEA)]));
        fs::write(dir.join(FILE), "{\"Sea\":").unwrap();
        let entry = ask(&art, dir, &["Sea/sea.frag"], None).unwrap().remove(0);
        assert_eq!(entry.state, State::Ask);
        ask(&art, dir, &["Sea/sea.frag"], Some(("Sea", true, vec![entry.digest]))).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join(FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            fs::rename(dir.join(FILE), dir.join("real")).unwrap();
            std::os::unix::fs::symlink(dir.join("real"), dir.join(FILE)).unwrap();
            assert!(ask(&art, dir, &["Sea/sea.frag"], None).is_err());
        }
    }

    #[test]
    fn unsuitable_files_are_not_shaders_and_art_never_serves_one() {
        let art = Art::new("/games/profile".as_ref());
        let (longest, long) = (" ".repeat(16 * 1024 - 1) + ";", " ".repeat(16 * 1024) + ";");
        art.mount(&package(
            "Pack",
            &[
                ("good.frag", SEA),
                ("CASE.FRAG", SEA),
                ("longest.frag", &longest),
                ("long.frag", &long),
                ("empty.frag", " \n"),
                ("directive.frag", "#define x\n;"),
                ("unicode.frag", "//\u{e9}\n;"),
                ("control.frag", ";\0"),
                ("wrong.txt", SEA),
            ],
        ));
        for (file, usable) in [
            ("good.frag", true),
            ("CASE.FRAG", true),
            ("longest.frag", true),
            ("long.frag", false),
            ("empty.frag", false),
            ("directive.frag", false),
            ("unicode.frag", false),
            ("control.frag", false),
            ("wrong.txt", false),
        ] {
            assert_eq!(art.shader(&format!("Pack/{file}")).is_some(), usable, "{file}");
            assert!(art.read(&format!("/games/profile/Pack/{file}")).is_err());
        }
    }
}
