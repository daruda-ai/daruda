use super::*;

fn pane(pane: u64) -> PaneRef {
    PaneRef {
        workspace: Default::default(),
        pane,
    }
}

#[test]
fn a_value_reads_back_as_the_tap_it_was_made_from() {
    for act in [Act::Select, Act::Stop] {
        let tap = Tap {
            generation: u64::MAX,
            index: 47,
            act,
        };
        assert_eq!(Tap::parse(&tap.token()), Some(tap), "{act:?}");
    }
}

/// No other button value reads as a row button's, nor a row button's as
/// a thread stop or a `/list` row.
#[test]
fn a_row_value_is_no_other_button_value() {
    let thread = uuid::Uuid::new_v4().simple().to_string();
    let malformed = [
        "hom:1:2".to_owned(),
        "hom:1:2:go".to_owned(),
        "hom:x:2:sel".to_owned(),
        "hom:1:-2:sel".to_owned(),
        "hom:1:2:sel:3".to_owned(),
        "hom".to_owned(),
        String::new(),
        "lst:7:0".to_owned(),
        crate::remote_channel::threads::stop::token(&thread),
        thread.clone(),
        format!("apv:{thread}"),
        format!("qst:{thread}"),
        format!("faq:{thread}"),
    ];
    for value in malformed {
        assert_eq!(Tap::parse(&value), None, "{value:?}");
    }
    let state = crate::remote_channel::command::CommandState::default();
    for act in [Act::Select, Act::Stop] {
        let token = Tap {
            generation: 7,
            index: 0,
            act,
        }
        .token();
        assert_eq!(
            crate::remote_channel::threads::stop::thread_of(&token),
            None
        );
        assert_eq!(state.resolve_token(&token), None);
    }
}

/// The same panes keep their generation; other panes, or the same in
/// another order, take a new one.
#[test]
fn a_board_naming_other_panes_takes_a_new_generation() {
    let mut numbering = Numbering::default();
    let first = numbering.number(vec![pane(1), pane(2)]);
    assert_eq!(numbering.number(vec![pane(1), pane(2)]), first);
    let reordered = numbering.number(vec![pane(2), pane(1)]);
    assert_ne!(reordered, first);
    assert_ne!(numbering.number(vec![pane(1), pane(2)]), reordered);
}
