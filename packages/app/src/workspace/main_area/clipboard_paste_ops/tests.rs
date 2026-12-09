use super::*;

#[test]
fn clipboard_paths_collect_every_copied_file_and_ignore_text() {
    let item = ClipboardItem {
        entries: vec![
            ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
                vec![PathBuf::from("/a b.png"), PathBuf::from("/c.txt")].into(),
            )),
            ClipboardEntry::String(gpui::ClipboardString::new("a b.png".into())),
        ],
    };
    assert_eq!(
        clipboard_paths(&item),
        [PathBuf::from("/a b.png"), PathBuf::from("/c.txt")]
    );
    assert!(clipboard_paths(&ClipboardItem::new_string("x".into())).is_empty());
}

fn image() -> ClipboardEntry {
    ClipboardEntry::Image(gpui::Image::from_bytes(
        gpui::ImageFormat::Png,
        vec![0x89, b'P', b'N', b'G'],
    ))
}

#[test]
fn an_image_only_clipboard_reaches_only_an_agent_tui() {
    let item = ClipboardItem {
        entries: vec![image()],
    };
    assert_eq!(TerminalPaste::of(&item, true), TerminalPaste::AttachImage);
    assert_eq!(TerminalPaste::of(&item, false), TerminalPaste::Nothing);
}

#[test]
fn copied_files_outrank_their_names_and_text_outranks_an_image() {
    let files = ClipboardItem {
        entries: vec![
            ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
                vec![PathBuf::from("/a.png")].into(),
            )),
            ClipboardEntry::String(gpui::ClipboardString::new("a.png".into())),
        ],
    };
    assert_eq!(
        TerminalPaste::of(&files, true),
        TerminalPaste::Paths(vec![PathBuf::from("/a.png")])
    );
    let text = ClipboardItem {
        entries: vec![
            image(),
            ClipboardEntry::String(gpui::ClipboardString::new("ls".into())),
        ],
    };
    assert_eq!(
        TerminalPaste::of(&text, true),
        TerminalPaste::Text("ls".into())
    );
    assert_eq!(
        TerminalPaste::of(&ClipboardItem::new_string(String::new()), true),
        TerminalPaste::Nothing
    );
}
