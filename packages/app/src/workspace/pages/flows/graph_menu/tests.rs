use super::*;
use crate::workspace::main_area::pane_menu::spec::MenuItemSpec;

const ID: FlowDetailId = FlowDetailId(1);

fn find<'a>(entries: &'a [MenuEntry], label: &str) -> Option<&'a MenuItemSpec> {
    entries.iter().find_map(|entry| match entry {
        MenuEntry::Item(spec) if spec.label().as_ref() == label => Some(spec),
        _ => None,
    })
}

/// The graph's own rows and nothing a pane would add: it has no split to
/// make and closes through the page.
#[test]
fn the_menu_holds_the_graphs_rows_only() {
    let entries = compose(ID, GraphSelection::default());
    assert!(find(&entries, &s::ctx::reload_flow_graph()).is_some());
    for forbidden in [
        s::common::close_tab(),
        s::menu::copy(),
        s::common::btn_stop(),
    ] {
        assert!(
            find(&entries, &forbidden).is_none(),
            "{forbidden} belongs to a pane"
        );
    }
}

/// Removing a line acts on the selected one, so the row is only live when
/// there is one — and present either way. Same rule as "Delete Node".
#[test]
fn removing_a_connection_needs_a_selected_line() {
    let without = compose(ID, GraphSelection::default());
    let with = compose(
        ID,
        GraphSelection {
            node: false,
            line: true,
        },
    );
    assert!(
        find(&without, &s::flow::remove_connection())
            .expect("the row is present with nothing selected")
            .is_disabled()
    );
    assert!(
        !find(&with, &s::flow::remove_connection())
            .expect("and with a line selected")
            .is_disabled()
    );
}

/// The two gates are independent: a line is not a node, nor the reverse.
#[test]
fn a_selected_line_is_not_a_selected_node() {
    let line_only = compose(
        ID,
        GraphSelection {
            node: false,
            line: true,
        },
    );
    assert!(
        find(&line_only, &s::flow::delete_node())
            .expect("present")
            .is_disabled()
    );
    let node_only = compose(
        ID,
        GraphSelection {
            node: true,
            line: false,
        },
    );
    assert!(
        find(&node_only, &s::flow::remove_connection())
            .expect("present")
            .is_disabled()
    );
}
