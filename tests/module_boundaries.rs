//! The Deezer layer, the player and the Media Controls must never depend
//! on the UI, so that a daemon can be split out later without a rewrite.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_sources(module: &str) -> Vec<PathBuf> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = vec![src.join(format!("{module}.rs"))];
    let mut directories = vec![src.join(module)];
    while let Some(directory) = directories.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            let path = entry.expect("readable source directory").path();
            if path.is_dir() {
                directories.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                sources.push(path);
            }
        }
    }
    sources.retain(|path| path.exists());
    sources
}

fn assert_independent_of_the_ui(module: &str) {
    let sources = rust_sources(module);
    assert!(!sources.is_empty(), "no sources found for {module}");
    for path in sources {
        let source = fs::read_to_string(&path).expect("readable source file");
        assert!(
            !source.contains("crate::ui") && !source.contains("ratatui"),
            "{} depends on the UI",
            path.display()
        );
    }
}

#[test]
fn the_deezer_layer_does_not_depend_on_the_ui() {
    assert_independent_of_the_ui("deezer");
}

#[test]
fn the_player_does_not_depend_on_the_ui() {
    assert_independent_of_the_ui("player");
}

#[test]
fn the_queue_does_not_depend_on_the_ui() {
    assert_independent_of_the_ui("queue");
}

#[test]
fn the_media_controls_do_not_depend_on_the_ui() {
    assert_independent_of_the_ui("media_controls");
}
