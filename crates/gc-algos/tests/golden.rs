mod common;
use gc_algos::{all, run};
use gc_core::params::defaults;
use std::path::PathBuf;

/// The hashes in `tests/golden` are Windows results. A few effects lean on `sin`, `powf` and
/// friends hard enough that the system's maths library changes some pixels, so Linux and macOS
/// keep the hashes that differ in `tests/golden/<os>/`.
#[test]
fn golden_hashes_match() {
    let src = common::fixture(256, 256);
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let bless = std::env::var_os("GC_BLESS").is_some();
    let dump = std::env::var_os("GC_DUMP").map(PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let mut failures = Vec::new();
    for e in all() {
        let id = e.meta().id;
        let out = run(*e, &src, &common::settings(), &defaults(e.meta().controls));
        if let Some(d) = &dump {
            std::fs::create_dir_all(d).unwrap();
            out.save(d.join(format!("{id}.png"))).unwrap();
        }
        let hash = blake3::hash(out.as_raw()).to_hex().to_string();
        let path = dir.join(format!("{id}.txt"));
        let own = dir.join(std::env::consts::OS).join(format!("{id}.txt"));
        if bless {
            if cfg!(windows) {
                std::fs::write(&path, &hash).unwrap();
            } else if std::fs::read_to_string(&path).is_ok_and(|h| h.trim() == hash) {
                let _ = std::fs::remove_file(&own);
            } else {
                std::fs::create_dir_all(own.parent().unwrap()).unwrap();
                std::fs::write(&own, &hash).unwrap();
            }
        } else {
            let path = if own.is_file() { own } else { path };
            match std::fs::read_to_string(&path) {
                Ok(expected) if expected.trim() == hash => {}
                Ok(expected) => {
                    failures.push(format!("{id}: expected {}, got {hash}", expected.trim()))
                }
                Err(_) => failures.push(format!(
                    "{id}: no golden file (run with GC_BLESS=1 after visual check)"
                )),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "golden mismatches:\n{}",
        failures.join("\n")
    );
}
