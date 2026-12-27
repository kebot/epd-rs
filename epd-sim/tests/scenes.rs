// SPDX-License-Identifier: AGPL-3.0-only
//! The scenes in files, as `epdctl test` runs them.
use epd_sim::report::SceneFile;

#[test]
fn scenes() {
    let mut bad = vec![];
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/scenes")).unwrap() {
        let (file, scene) = SceneFile::load(&f.unwrap().path()).unwrap();
        for why in file.expect.failures(&scene.run().summary()) { bad.push(format!("{}: {why}", scene.name)); }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
