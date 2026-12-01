use std::os::unix::fs::PermissionsExt;

use ratatui::crossterm::event::KeyCode;

use crate::support::{
    ACCOUNT_CALL, FREE_ACCOUNT, Harness, Launch, PAID_ACCOUNT, REJECTED_ARL, TEST_ARL, Upstream,
};

/// The title of the sign-in screen's border.
const SIGN_IN_TITLE: &str = "Sign in to Deezer";

/// The title of the search popup, open over the playback screen once signed
/// in.
const SEARCH_TITLE: &str = "\u{f002} Search";

/// Another made-up ARL, for when the first one is refused.
const OTHER_ARL: &str = "fedcba9876543210fedcba9876543210OTHERARL";

fn paste_and_submit(harness: &mut Harness, arl: &str) {
    harness.paste(arl);
    harness.press(KeyCode::Enter);
}

fn assert_signed_in(harness: &Harness) {
    let screen = harness.screen();
    assert!(screen.contains("Now Playing"), "{screen}");
    assert!(screen.contains(SEARCH_TITLE), "{screen}");
    assert!(!screen.contains(SIGN_IN_TITLE), "{screen}");
}

fn assert_signed_out(harness: &Harness) {
    let screen = harness.screen();
    assert!(screen.contains(SIGN_IN_TITLE), "{screen}");
    assert!(!screen.contains("Now Playing"), "{screen}");
}

/// The ARLs sent to Deezer's account call, in order.
fn arls_sent(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.method == "POST" && request.target == ACCOUNT_CALL)
        .map(|request| request.header("cookie").unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn with_no_stored_arl_launch_asks_for_one_with_help_on_where_to_find_it() {
    let harness = Launch::signed_out().start();

    assert_signed_out(&harness);
    let screen = harness.screen();
    assert!(screen.contains("Paste your ARL"), "{screen}");
    assert!(screen.contains("cookie named arl"), "{screen}");
    assert!(screen.contains("ODN_ARL"), "{screen}");
    assert!(arls_sent(&harness).is_empty());
}

#[test]
fn the_arl_field_is_masked() {
    let mut harness = Launch::signed_out().start();

    harness.paste(TEST_ARL);

    let screen = harness.screen();
    assert!(!screen.contains(TEST_ARL), "{screen}");
    assert!(!screen.contains("TESTARL"), "{screen}");
    assert!(screen.contains("••••••••"), "{screen}");
}

#[test]
fn a_paid_account_is_signed_in_and_its_arl_stored_for_its_owner_only() {
    let mut harness = Launch::signed_out().account(PAID_ACCOUNT).start();

    paste_and_submit(&mut harness, TEST_ARL);

    assert_signed_in(&harness);
    assert_eq!(arls_sent(&harness), vec![format!("arl={TEST_ARL}")]);
    let path = harness.arl_path();
    assert_eq!(
        std::fs::read_to_string(&path).expect("stored ARL"),
        TEST_ARL
    );
    let mode = std::fs::metadata(&path)
        .expect("stored ARL")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    assert!(!path.ends_with("config.toml"));
}

#[test]
fn the_next_launch_signs_in_without_asking() {
    let mut first = Launch::signed_out().account(PAID_ACCOUNT).start();
    paste_and_submit(&mut first, TEST_ARL);
    let data = first.close();

    let next = Launch::signed_out()
        .data_dir(data)
        .account(PAID_ACCOUNT)
        .start();

    assert_signed_in(&next);
    assert_eq!(arls_sent(&next), vec![format!("arl={TEST_ARL}")]);
}

#[test]
fn an_arl_from_the_environment_is_used_without_asking_and_not_stored() {
    let harness = Launch::signed_out()
        .environment_arl(TEST_ARL)
        .account(PAID_ACCOUNT)
        .start();

    assert_signed_in(&harness);
    assert_eq!(arls_sent(&harness), vec![format!("arl={TEST_ARL}")]);
    assert!(!harness.arl_path().exists());
}

#[test]
fn the_environment_takes_precedence_over_the_stored_arl() {
    let harness = Launch::signed_out()
        .stored_arl(OTHER_ARL)
        .environment_arl(TEST_ARL)
        .account(PAID_ACCOUNT)
        .start();

    assert_signed_in(&harness);
    assert_eq!(arls_sent(&harness), vec![format!("arl={TEST_ARL}")]);
}

#[test]
fn a_rejected_arl_says_so_and_another_can_be_pasted() {
    let mut harness = Launch::signed_out().account(REJECTED_ARL).start();

    paste_and_submit(&mut harness, OTHER_ARL);

    assert_signed_out(&harness);
    let screen = harness.screen();
    assert!(screen.contains("Deezer rejected this ARL"), "{screen}");
    assert!(!harness.arl_path().exists());

    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", ACCOUNT_CALL, PAID_ACCOUNT);
    paste_and_submit(&mut harness, TEST_ARL);

    assert_signed_in(&harness);
    assert_eq!(
        std::fs::read_to_string(harness.arl_path()).expect("stored ARL"),
        TEST_ARL
    );
}

#[test]
fn a_stored_arl_that_is_rejected_brings_back_the_sign_in_screen() {
    let harness = Launch::signed_out()
        .stored_arl(TEST_ARL)
        .account(REJECTED_ARL)
        .start();

    assert_signed_out(&harness);
    let screen = harness.screen();
    assert!(screen.contains("Deezer rejected this ARL"), "{screen}");
}

#[test]
fn a_free_account_is_refused_and_nothing_is_stored() {
    let mut harness = Launch::signed_out().account(FREE_ACCOUNT).start();

    paste_and_submit(&mut harness, TEST_ARL);

    assert_signed_out(&harness);
    let screen = harness.screen();
    assert!(
        screen.contains("a paid Deezer subscription is required"),
        "{screen}"
    );
    assert!(!harness.arl_path().exists());
}

#[test]
fn something_that_is_not_an_arl_is_not_sent() {
    let mut harness = Launch::signed_out().account(PAID_ACCOUNT).start();

    paste_and_submit(&mut harness, "not an arl; really");

    assert_signed_out(&harness);
    let screen = harness.screen();
    assert!(screen.contains("That is not an ARL"), "{screen}");
    assert!(arls_sent(&harness).is_empty());
}

#[test]
fn the_arl_never_appears_on_screen_or_in_error_messages() {
    // No answer to the account call: Deezer fails with an HTTP error.
    let mut unreachable = Launch::signed_out().start();
    paste_and_submit(&mut unreachable, TEST_ARL);
    let mut rejected = Launch::signed_out().account(REJECTED_ARL).start();
    paste_and_submit(&mut rejected, TEST_ARL);
    let free = Launch::signed_out()
        .environment_arl(TEST_ARL)
        .account(FREE_ACCOUNT)
        .start();

    let screen = unreachable.screen();
    assert!(screen.contains("Could not check the ARL"), "{screen}");
    for harness in [&unreachable, &rejected, &free] {
        let screen = harness.screen();
        assert!(!screen.contains("TESTARL"), "{screen}");
    }
}

#[test]
fn the_arl_is_redacted_from_debug_output() {
    let arl = odn::deezer::Arl::new(TEST_ARL).expect("a well-formed test ARL");

    let debug = format!("{arl:?}");

    assert!(!debug.contains("TESTARL"), "{debug}");
}

#[test]
fn the_sign_in_footer_lists_its_keys() {
    let harness = Launch::signed_out().start();

    let screen = harness.screen();
    let footer = screen.lines().last().unwrap_or_default();
    assert!(footer.contains("Enter Sign in"), "{footer}");
    assert!(footer.contains("Ctrl+C Quit"), "{footer}");
}
