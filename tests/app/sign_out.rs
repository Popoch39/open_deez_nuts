use std::process::{Command, Output};

use odn::arl_store::ArlStore;
use odn::deezer::Arl;

use crate::support::{TEST_ARL, TempDir};

/// Runs the real `odn` binary with `data_home` as its XDG data directory.
fn odn(arguments: &[&str], data_home: &TempDir) -> Output {
    Command::new(env!("CARGO_BIN_EXE_odn"))
        .args(arguments)
        .env("XDG_DATA_HOME", data_home.path())
        .env_remove("ODN_ARL")
        .output()
        .expect("odn runs")
}

#[test]
fn the_logout_command_deletes_the_stored_arl() {
    let data_home = TempDir::new();
    let store = ArlStore::in_data_home(data_home.path());
    store
        .save(&Arl::new(TEST_ARL).expect("a well-formed test ARL"))
        .expect("the test ARL is stored");

    let output = odn(&["logout"], &data_home);

    assert!(output.status.success(), "{output:?}");
    assert!(!store.path().exists());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Signed out"), "{stdout}");
    assert!(!stdout.contains("TESTARL"), "{stdout}");
}

#[test]
fn the_logout_command_says_so_when_no_arl_is_stored() {
    let data_home = TempDir::new();

    let output = odn(&["logout"], &data_home);

    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No ARL is stored"), "{stdout}");
}

#[test]
fn an_unknown_command_is_refused_without_echoing_it() {
    let data_home = TempDir::new();

    let output = odn(&[TEST_ARL], &data_home);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Usage: odn"), "{stderr}");
    assert!(!stderr.contains("TESTARL"), "{stderr}");
}
