use super::*;

fn port_row_label(entry: &PortEntry) -> String {
    format!("{}  {}  {}", entry.port, entry.process, entry.address)
}

fn workspace_entry(address: &str, lane_label: &str) -> PortEntry {
    PortEntry {
        port: port_number(address),
        address: address.to_string(),
        process: "node".to_string(),
        kind: PortKind::Workspace {
            lane_label: lane_label.to_string(),
            confidence: crate::lane::port_attribution::AttributionConfidence::Cwd,
        },
    }
}

fn external_entry(address: &str) -> PortEntry {
    PortEntry {
        port: port_number(address),
        address: address.to_string(),
        process: "node".to_string(),
        kind: PortKind::External,
    }
}

fn port_number(address: &str) -> u16 {
    address
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .unwrap_or(0)
}

#[test]
fn groups_attributed_ports_by_lane() {
    let ports = vec![
        workspace_entry("127.0.0.1:3000", "app/main"),
        workspace_entry("127.0.0.1:3001", "app/main"),
        workspace_entry("127.0.0.1:8080", "app/feature"),
    ];
    let groups = workspace_groups(&ports);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].0, "app/feature");
    assert_eq!(groups[0].1.len(), 1);
    assert_eq!(groups[1].0, "app/main");
    assert_eq!(
        groups[1]
            .1
            .iter()
            .map(|entry| entry.port)
            .collect::<Vec<_>>(),
        vec![3000, 3001]
    );
    assert!(external_ports(&ports).is_empty());
}

#[test]
fn external_ports_are_sorted_by_port_host_and_process() {
    let mut a = external_entry("127.0.0.1:5432");
    a.process = "postgres".to_string();
    let mut b = external_entry("*:5432");
    b.process = "docker".to_string();
    let mut c = external_entry("*:6379");
    c.process = "redis".to_string();

    let ports = external_ports(&[c, a, b]);
    assert_eq!(
        ports
            .iter()
            .map(|entry| (entry.port, entry.address.as_str(), entry.process.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (5432, "*:5432", "docker"),
            (5432, "127.0.0.1:5432", "postgres"),
            (6379, "*:6379", "redis"),
        ]
    );
}

#[test]
fn unattributed_ports_are_external_only() {
    let ports = vec![
        workspace_entry("127.0.0.1:3000", "app/main"),
        external_entry("*:5432"),
    ];
    let groups = workspace_groups(&ports);
    let external = external_ports(&ports);
    assert_eq!(groups.len(), 1);
    assert_eq!(external.len(), 1);
    assert_eq!(external[0].address, "*:5432");
}

#[test]
fn all_external_yields_no_workspace_groups() {
    let ports = vec![external_entry("*:5432"), external_entry("*:6379")];
    assert!(workspace_groups(&ports).is_empty());
    assert_eq!(external_ports(&ports).len(), 2);
}

#[test]
fn container_ports_share_the_external_bucket() {
    let ports = vec![PortEntry {
        port: 0,
        address: "*:5000".to_string(),
        process: "com.docker.backend".to_string(),
        kind: PortKind::Container,
    }];
    assert!(workspace_groups(&ports).is_empty());
    assert_eq!(external_ports(&ports).len(), 1);
}

#[test]
fn trigger_label_shows_full_word_at_full_density() {
    assert!(trigger_label(3, StatusBarDensity::Full).starts_with(
        &crate::surface::strings::settings::status_bar_ports_label(3)
    ));
}

#[test]
fn trigger_label_is_bare_count_when_reduced() {
    assert_eq!(trigger_label(3, StatusBarDensity::Compact), "3");
    assert_eq!(trigger_label(3, StatusBarDensity::IconOnly), "3");
}

/// The chevron is reserved for pills you pick a value from; a port count
/// is a reading, and two chevrons in a row read as noise once the usage
/// chip sits beside it.
#[test]
fn trigger_label_carries_no_dropdown_chevron() {
    let chevron = crate::surface::glyphs::TASK_PILL_CHEVRON.trim();
    for density in [
        StatusBarDensity::Full,
        StatusBarDensity::Compact,
        StatusBarDensity::IconOnly,
    ] {
        assert!(!trigger_label(3, density).contains(chevron));
    }
}

#[test]
fn the_header_shows_counts_only_once_the_scan_has_them() {
    let summary = SharedString::from("summary");
    assert_eq!(header_state(PortScanStatus::Pending, summary.clone()), None);
    assert_eq!(
        header_state(PortScanStatus::Unavailable, summary.clone()),
        None
    );
    assert_eq!(
        header_state(PortScanStatus::Available, summary.clone()),
        Some(summary)
    );
}

#[test]
fn summary_label_distinguishes_scan_states() {
    assert_eq!(
        summary_label(PortScanStatus::Pending, 0, 0),
        crate::surface::strings::settings::status_bar_ports_scanning()
    );
    assert_eq!(
        summary_label(PortScanStatus::Unavailable, 0, 0),
        crate::surface::strings::settings::status_bar_ports_scan_unavailable()
    );
    assert_eq!(
        summary_label(PortScanStatus::Available, 1, 2),
        crate::surface::strings::settings::status_bar_ports_summary(1, 2)
    );
}

#[test]
fn port_row_label_keeps_copyable_address_visible() {
    let entry = PortEntry {
        port: 5432,
        address: "127.0.0.1:5432".to_string(),
        process: "postgres".to_string(),
        kind: PortKind::External,
    };
    assert_eq!(port_row_label(&entry), "5432  postgres  127.0.0.1:5432");
}

/// The process column is the flex remainder of the fixed table width.
/// Guard the budget so a future width tweak can't starve it below the
/// 118px it had as a fixed column (where "Obsidian Helper (Renderer)"
/// already truncated).
#[test]
fn process_column_flex_keeps_a_usable_budget() {
    let process_flex =
        PORT_TABLE_WIDTH - PORT_TABLE_PORT_W - PORT_TABLE_ADDRESS_W - 2.0 * PORT_TABLE_GAP;
    assert!(
        process_flex >= 118.0,
        "process column shrank to {process_flex}px — rebalance the table widths"
    );
}

struct DropdownProbe {
    ports: Vec<PortEntry>,
}

impl gpui::Render for DropdownProbe {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        div().size_full().child(render(
            &self.ports,
            PortScanStatus::Available,
            StatusBarDensity::Full,
            cx,
        ))
    }
}

/// Reproduces the real interaction path: click the actual status-bar
/// trigger through `render()` with enough ports to overflow
/// `PORT_MENU_SCROLL_MAX_H`, then assert the mounted `ui::scroll_area`
/// is capped and its scrollbar overlay is pinned (the primitive's own
/// test proves the scroll math; this proves the full chain mounts it).
#[gpui::test]
async fn opening_the_real_dropdown_caps_the_scroll_body_height(cx: &mut gpui::TestAppContext) {
    crate::test_support::init_gpui_component(cx);
    let ports: Vec<PortEntry> = (0..40)
        .map(|i| external_entry(&format!("127.0.0.1:{}", 4000 + i)))
        .collect();
    let (_probe, cx) = cx.add_window_view(move |_, _| DropdownProbe { ports });
    cx.run_until_parked();

    let trigger = cx
        .debug_bounds("status-ports-trigger")
        .expect("trigger button painted");
    cx.simulate_click(trigger.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    let wrapper = cx
        .debug_bounds("ports-scroll-wrapper")
        .expect("dropdown opened and the scroll wrapper painted");
    assert!(
        wrapper.size.height <= gpui::px(PORT_MENU_SCROLL_MAX_H),
        "scroll wrapper is {:?} tall — must be capped at {PORT_MENU_SCROLL_MAX_H}px",
        wrapper.size.height
    );
    assert!(
        wrapper.size.height > gpui::px(0.),
        "scroll wrapper painted with zero height — content collapsed"
    );

    // The scrollbar overlay must coincide with the scroll wrapper —
    // the ports-dropdown misplacement regression (thumb painted under
    // the popup's bottom edge), now owned by `ui::scroll_area`.
    let bar_layer = cx
        .debug_bounds("ports-scroll-scrollbar-layer")
        .expect("scrollbar overlay painted");
    assert_eq!(
        bar_layer, wrapper,
        "scrollbar overlay is not pinned to the scroll wrapper — \
             the thumb will paint outside the dropdown"
    );
    let header = cx.debug_bounds("ports-table-header").unwrap();
    let row = cx.debug_bounds("ports-table-row-0").unwrap();
    assert_eq!(header.left(), row.left());
    assert_eq!(header.size.width, row.size.width);
}

/// The panel is a [`Popover`], so a click inside it (a row's
/// clipboard-copy click, or blank space beside the scrollbar) must
/// leave it open. This regressed under `PopupMenu`, whose `confirm()`
/// dismisses unconditionally on any clicked item — the reason the
/// dropdown is a popover panel and not a menu.
#[gpui::test]
async fn clicking_inside_the_port_list_keeps_the_dropdown_open(cx: &mut gpui::TestAppContext) {
    crate::test_support::init_gpui_component(cx);
    let ports: Vec<PortEntry> = (0..40)
        .map(|i| external_entry(&format!("127.0.0.1:{}", 4000 + i)))
        .collect();
    let (_probe, cx) = cx.add_window_view(move |_, _| DropdownProbe { ports });
    cx.run_until_parked();

    let trigger = cx
        .debug_bounds("status-ports-trigger")
        .expect("trigger button painted");
    cx.simulate_click(trigger.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    let wrapper = cx
        .debug_bounds("ports-scroll-wrapper")
        .expect("dropdown opened and the scroll wrapper painted");

    // A click well inside the list body, away from the trigger and
    // away from the scrollbar's own hit strip on the far right edge.
    let inside_the_list = wrapper.origin + gpui::point(wrapper.size.width / 4., px(40.));
    cx.simulate_click(inside_the_list, gpui::Modifiers::none());
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("ports-scroll-wrapper").is_some(),
        "dropdown dismissed by a click inside the port list"
    );

    // Outside click is the dismissal affordance — the popover's
    // `on_mouse_down_out` must close the panel.
    let outside = wrapper.origin
        + gpui::point(
            wrapper.size.width + px(100.),
            wrapper.size.height + px(100.),
        );
    cx.simulate_click(outside, gpui::Modifiers::none());
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("ports-scroll-wrapper").is_none(),
        "dropdown stayed open after a click outside the panel"
    );
}
