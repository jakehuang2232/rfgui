use super::*;

fn forward(text: &str) -> KeyOutcome {
    KeyOutcome::Forward(Some(text.into()))
}

#[test]
fn plain_typing_reaches_the_application_with_its_text() {
    let turn = KeyTurn {
        inserted: Some("a".into()),
        ..Default::default()
    };
    assert_eq!(turn.finish(Some("a"), false), forward("a"));
}

#[test]
fn text_the_input_method_replaced_is_committed_instead_of_typed() {
    let turn = KeyTurn {
        inserted: Some("，".into()),
        ..Default::default()
    };
    assert_eq!(
        turn.finish(Some(","), false),
        KeyOutcome::Commit("，".into())
    );
}

#[test]
fn keys_used_by_a_composition_do_not_reach_the_application() {
    assert_eq!(
        KeyTurn::default().finish(Some("j"), true),
        KeyOutcome::Consumed
    );
    let ended = KeyTurn {
        was_composing: true,
        ..Default::default()
    };
    assert_eq!(ended.finish(Some("\u{1b}"), false), KeyOutcome::Consumed);
    // Return confirms the text. Some input methods also send the command.
    let confirmed = KeyTurn {
        was_composing: true,
        committed: true,
        command: true,
        ..Default::default()
    };
    assert_eq!(confirmed.finish(Some("\r"), false), KeyOutcome::Consumed);
}

#[test]
fn commands_and_ignored_keys_are_forwarded_without_text() {
    let command = KeyTurn {
        command: true,
        ..Default::default()
    };
    assert_eq!(command.finish(Some("\r"), false), KeyOutcome::Forward(None));
    assert_eq!(
        KeyTurn::default().finish(Some("j"), false),
        KeyOutcome::Forward(None)
    );
}
