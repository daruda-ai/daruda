//! Status bar's Ports segment — one chip whose count is only the
//! listening TCP ports owned by an open lane in *this* workspace
//! (`sync::ports` scans system-wide, `lane::port_attribution` narrows
//! it down). Ports the scan found but no open lane claims are secondary
//! context in the same dropdown. Workspace ports render first; external
//! ports render below them as table rows. The summary and column header
//! stay fixed while the port list body scrolls inside the window.

use super::StatusBarDensity;
use crate::ui::button_status_pill;
use crate::ui::theme;
use crate::workspace::sync::ports::{PortEntry, PortKind, PortScanStatus};
use gpui::{AnyElement, App, ClipboardItem, IntoElement, SharedString, div, prelude::*, px};
use std::collections::BTreeMap;

const PORT_MENU_SCROLL_MAX_H: f32 = 360.0;
const PORT_TABLE_WIDTH: f32 = 340.0;
const PORT_TABLE_PORT_W: f32 = 46.0;
/// Fits the widest common bind address (`255.255.255.255:65535`) at the
/// status-bar font. Rarer, longer forms (bracketed IPv6) clip visually,
/// but the row click still copies the full string. The process column is
/// the flex one — process names are the unbounded field, so the table's
/// slack goes where it's needed instead of pooling after short addresses.
const PORT_TABLE_ADDRESS_W: f32 = 124.0;
const PORT_TABLE_GAP: f32 = 10.0;
const PORT_SECTION_GAP: f32 = 4.0;
const PORT_ROW_RADIUS: f32 = 3.0;

/// Render the Ports trigger button. The trigger count is workspace
/// ports only; non-workspace ports remain available from the dropdown
/// but never become their own status-bar chip.
///
/// The dropdown is a [`Popover`] panel, not a `PopupMenu`: the port list
/// is a browsing surface (scroll, click a row to copy) and menu items
/// dismiss on click. The panel closes on outside click or Escape only;
/// each workspace render rebuilds the content closure from the current
/// scan, so an open panel tracks live port updates.
pub(super) fn render(
    ports: &[PortEntry],
    status: PortScanStatus,
    density: StatusBarDensity,
    cx: &App,
) -> impl IntoElement {
    let groups = workspace_groups(ports);
    let external = external_ports(ports);
    let workspace_count: usize = groups.iter().map(|(_, ports)| ports.len()).sum();
    let external_count = external.len();
    let label = SharedString::from(trigger_label(workspace_count, density));
    let summary = SharedString::from(summary_label(status, workspace_count, external_count));
    super::menu::popover("status-ports-popover", cx)
        .trigger(
            button_status_pill("status-ports", label, cx)
                .text_size(px(theme::STATUS_BAR_FONT_SIZE))
                .debug_selector(|| "status-ports-trigger".into())
                .tooltip(summary.clone()),
        )
        .content(move |_, window, cx| {
            super::menu::panel(
                window,
                PORT_TABLE_WIDTH + theme::SCROLL_AREA_GUTTER,
                PORT_MENU_SCROLL_MAX_H,
            )
            .child(ports_panel(status, &groups, &external, summary.clone(), cx))
        })
}

/// Dropdown panel body: the shared header (title, the scan's counts), a
/// separator, then — once the scan has data — the column header and the
/// scrollable port table.
fn ports_panel(
    status: PortScanStatus,
    groups: &[(String, Vec<PortEntry>)],
    external: &[PortEntry],
    summary: SharedString,
    cx: &App,
) -> AnyElement {
    let t = theme::current(cx);
    let panel = div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(PORT_SECTION_GAP))
        .text_size(px(theme::STATUS_BAR_FONT_SIZE))
        .child(super::menu::panel_header(
            crate::surface::strings::settings::status_bar_ports_menu_title(),
            header_state(status, summary),
            super::menu::Tone::Plain,
            cx,
        ))
        .child(super::menu::panel_separator());
    let status_line = |label: String| super::menu::panel_body(status_row(label, cx));
    match status {
        PortScanStatus::Pending => panel.child(status_line(
            crate::surface::strings::settings::status_bar_ports_scanning(),
        )),
        PortScanStatus::Unavailable => panel.child(status_line(
            crate::surface::strings::settings::status_bar_ports_scan_unavailable(),
        )),
        PortScanStatus::Available if groups.is_empty() && external.is_empty() => panel.child(
            status_line(crate::surface::strings::settings::status_bar_ports_no_workspace()),
        ),
        // The column header clears the scrollbar the way the rows do.
        PortScanStatus::Available => panel
            .child(
                super::menu::panel_row(table_header())
                    .pr(px(theme::SCROLL_AREA_GUTTER))
                    .text_color(t.text_subtle),
            )
            .child(super::menu::panel_body(port_scroll_body(
                groups, external, cx,
            ))),
    }
    .into_any_element()
}

/// The header's state: the counts once the scan has them. While it scans or
/// cannot, the body says so and the header stays quiet rather than repeat it.
fn header_state(status: PortScanStatus, summary: SharedString) -> Option<SharedString> {
    matches!(status, PortScanStatus::Available).then_some(summary)
}

fn summary_label(status: PortScanStatus, workspace_count: usize, external_count: usize) -> String {
    match status {
        PortScanStatus::Pending => crate::surface::strings::settings::status_bar_ports_scanning(),
        PortScanStatus::Unavailable => {
            crate::surface::strings::settings::status_bar_ports_scan_unavailable()
        }
        PortScanStatus::Available => crate::surface::strings::settings::status_bar_ports_summary(
            workspace_count,
            external_count,
        ),
    }
}

/// `"Ports: N"` at `Full`; bare `"N"` at `Compact`/`IconOnly` — the count is
/// the only information that survives every tier. No dropdown chevron: this
/// is a reading, not a control, and the pill's hover state already says it
/// is clickable.
fn trigger_label(count: usize, density: StatusBarDensity) -> String {
    if density.is_reduced() {
        count.to_string()
    } else {
        crate::surface::strings::settings::status_bar_ports_label(count)
    }
}

/// Ports owned by an open lane, grouped by lane label (`(lane_label,
/// ports)`), sorted by lane label and then port/host/process.
fn workspace_groups(ports: &[PortEntry]) -> Vec<(String, Vec<PortEntry>)> {
    let mut groups: BTreeMap<String, Vec<PortEntry>> = BTreeMap::new();
    for entry in ports {
        let PortKind::Workspace { lane_label, .. } = &entry.kind else {
            continue;
        };
        groups
            .entry(lane_label.clone())
            .or_default()
            .push(entry.clone());
    }
    let mut groups: Vec<(String, Vec<PortEntry>)> = groups.into_iter().collect();
    for (_, ports) in &mut groups {
        ports.sort_by(compare_display_ports);
    }
    groups
}

/// Ports no open lane's cwd/command line claimed. Container-attributed
/// rows live here too, matching Orca's `kind !== "workspace"` grouping.
fn external_ports(ports: &[PortEntry]) -> Vec<PortEntry> {
    let mut external: Vec<PortEntry> = ports
        .iter()
        .filter(|p| !matches!(p.kind, PortKind::Workspace { .. }))
        .cloned()
        .collect();
    external.sort_by(compare_display_ports);
    external
}

fn compare_display_ports(a: &PortEntry, b: &PortEntry) -> std::cmp::Ordering {
    a.port
        .cmp(&b.port)
        .then_with(|| sort_host_for_address(&a.address).cmp(&sort_host_for_address(&b.address)))
        .then_with(|| a.address.cmp(&b.address))
        .then_with(|| a.process.cmp(&b.process))
}

fn sort_host_for_address(address: &str) -> String {
    address
        .rsplit_once(':')
        .map_or(address, |(host, _)| host)
        .trim_matches(['[', ']'])
        .to_string()
}

fn port_scroll_body(
    groups: &[(String, Vec<PortEntry>)],
    external: &[PortEntry],
    cx: &App,
) -> AnyElement {
    let mut content = div()
        .flex()
        .flex_col()
        .gap(px(PORT_SECTION_GAP))
        .w_full()
        .pr(px(theme::SCROLL_AREA_GUTTER))
        .text_size(px(theme::STATUS_BAR_FONT_SIZE));
    let mut row_ix = 0usize;

    if groups.is_empty() {
        content = content.child(status_row(
            crate::surface::strings::settings::status_bar_ports_no_workspace(),
            cx,
        ));
    } else {
        let workspace_count: usize = groups.iter().map(|(_, ports)| ports.len()).sum();
        content = content.child(section_label(
            crate::surface::strings::settings::status_bar_ports_workspace_count(workspace_count),
            cx,
        ));
        for (label, ports) in groups {
            content = content.child(section_label(label.clone(), cx));
            for entry in ports {
                content = content.child(port_click_row(row_ix, entry, cx));
                row_ix += 1;
            }
        }
    }

    if !external.is_empty() {
        content = content.child(section_label(
            crate::surface::strings::settings::status_bar_ports_external_count(external.len()),
            cx,
        ));
        for entry in external {
            content = content.child(port_click_row(row_ix, entry, cx));
            row_ix += 1;
        }
    }

    crate::ui::scroll_area("ports-scroll", px(PORT_MENU_SCROLL_MAX_H), content)
        .fill()
        .max_h(px(PORT_MENU_SCROLL_MAX_H))
        .into_any_element()
}

fn section_label(label: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = theme::current(cx);
    div()
        .pt(px(PORT_SECTION_GAP))
        .text_color(t.text_subtle)
        .child(label.into())
}

fn status_row(label: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = theme::current(cx);
    div().w_full().text_color(t.text_subtle).child(label.into())
}

fn port_click_row(row_ix: usize, entry: &PortEntry, cx: &App) -> AnyElement {
    let t = theme::current(cx);
    let address = entry.address.clone();
    div()
        .id(("ports-menu-row", row_ix))
        .debug_selector(move || format!("ports-table-row-{row_ix}"))
        .rounded(px(PORT_ROW_RADIUS))
        .cursor_pointer()
        .hover(|this| this.bg(t.status_bar_account_hover_bg))
        .on_click(move |_, _window, app| {
            app.write_to_clipboard(ClipboardItem::new_string(address.clone()));
        })
        .child(table_row(entry))
        .into_any_element()
}

fn table_header() -> AnyElement {
    port_table_row(
        crate::surface::strings::settings::status_bar_ports_table_port(),
        crate::surface::strings::settings::status_bar_ports_table_process(),
        crate::surface::strings::settings::status_bar_ports_table_address(),
    )
    .debug_selector(|| "ports-table-header".into())
    .into_any_element()
}

fn table_row(entry: &PortEntry) -> AnyElement {
    port_table_row(
        entry.port.to_string(),
        entry.process.clone(),
        entry.address.clone(),
    )
    .into_any_element()
}

fn port_table_row(
    port: impl Into<SharedString>,
    process: impl Into<SharedString>,
    address: impl Into<SharedString>,
) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(PORT_TABLE_GAP))
        .w_full()
        .text_size(px(theme::STATUS_BAR_FONT_SIZE))
        .child(port_table_cell(PORT_TABLE_PORT_W, port))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(process.into()),
        )
        .child(port_table_cell(PORT_TABLE_ADDRESS_W, address))
}

fn port_table_cell(width: f32, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .w(px(width))
        .overflow_hidden()
        .whitespace_nowrap()
        .child(text.into())
}

#[cfg(test)]
mod tests;
