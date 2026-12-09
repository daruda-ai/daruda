use super::*;

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn an_unstated_and_an_empty_environment_both_render_as_empty_text() {
    assert_eq!(env_field_text(None), "");
    assert_eq!(env_field_text(Some(&[])), "");
}

#[test]
fn a_stated_environment_renders_one_pair_per_line() {
    let env = pairs(&[("A", "1"), ("CODEX_CONFIG", r#"{"a":true}"#)]);
    assert_eq!(env_field_text(Some(&env)), "A=1\nCODEX_CONFIG={\"a\":true}");
}

#[test]
fn text_and_value_round_trip_through_the_field() {
    let env = pairs(&[("A", "1"), ("B", "two words")]);
    let text = env_field_text(Some(&env));
    assert_eq!(stated_env(&text, None), Ok(Some(env)));
}

/// The three-state distinction at the field level: the same empty text
/// means two different things depending on whether the preset ships an
/// environment to opt out of.
#[test]
fn empty_text_clears_a_shipping_preset_and_states_none_otherwise() {
    let base = pairs(&[("CODEX_CONFIG", "{}")]);
    assert_eq!(stated_env("", Some(&base)), Ok(Some(Vec::new())));
    assert_eq!(stated_env("   \n\n  ", Some(&base)), Ok(Some(Vec::new())));

    assert_eq!(stated_env("", None), Ok(None));
    assert_eq!(stated_env("", Some(&[])), Ok(None));
}

#[test]
fn a_malformed_line_is_reported_verbatim() {
    assert_eq!(
        stated_env("CODEX_CONFIG", None),
        Err(EnvFieldError::MalformedLine("CODEX_CONFIG".into()))
    );
    assert_eq!(
        stated_env("A=1\n  =2  ", None),
        Err(EnvFieldError::MalformedLine("=2".into()))
    );
}

/// The injection this refuses: `daruda_config::assemble_launch_command`
/// quotes an env value but emits the *name* bare, so a name carrying `;`
/// would run as its own command inside the remote `sh -c` script. The
/// field is one of the two places that has to catch it.
#[test]
fn a_name_that_could_break_out_of_the_remote_shell_is_refused() {
    assert_eq!(
        stated_env("K; echo PWNED >&2 ; X=1", None),
        Err(EnvFieldError::UnusableName("K; echo PWNED >&2 ; X".into()))
    );
    for bad in [
        "MY VAR=1", "2FAST=1", "K`pwd`=1", "K$X=1", "K-DASH=1", "K.DOT=1", "K'q=1",
    ] {
        assert!(
            matches!(stated_env(bad, None), Err(EnvFieldError::UnusableName(_))),
            "{bad} must be refused"
        );
    }
    // The charset itself still passes, including a leading underscore and
    // digits after the first character.
    assert!(stated_env("_K1=1\nCODEX_CONFIG={}", None).is_ok());
}

/// One bad name refuses the whole field rather than silently dropping
/// that pair: unlike the config-load path (which cannot fail without
/// discarding the user's entire file), the editor can say so and let the
/// user fix it.
#[test]
fn one_unusable_name_refuses_the_whole_field() {
    assert_eq!(
        stated_env("GOOD=1\nBAD NAME=2", None),
        Err(EnvFieldError::UnusableName("BAD NAME".into()))
    );
}

#[test]
fn following_the_base_ignores_spacing_but_not_content() {
    let base = pairs(&[("A", "1"), ("B", "2")]);
    assert!(env_follows_base("A=1\nB=2", &base));
    assert!(env_follows_base("  A =  1 \n\nB=2\n", &base));
    // Key order does not matter: both sides are keyed.
    assert!(env_follows_base("B=2\nA=1", &base));
    assert!(!env_follows_base("A=1", &base));
    assert!(!env_follows_base("", &base));
    assert!(!env_follows_base("A=1\nB=2\nC=3", &base));
    // Unparseable text is not the preset's value either.
    assert!(!env_follows_base("nonsense", &base));
}
