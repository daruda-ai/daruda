use super::*;
use gpui::{Render, TestAppContext, VisualTestContext};

struct Probe {
    single: Entity<crate::ui::InputState>,
    multi: Entity<crate::ui::TextareaState>,
    choice: Choice<bool>,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(400.))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("single")
                    .debug_selector(|| "single".into())
                    .child(crate::ui::form_input(&self.single, cx, 0)),
            )
            .child(
                div()
                    .id("multi")
                    .debug_selector(|| "multi".into())
                    .child(crate::ui::form_input(&self.multi, cx, 1)),
            )
            .child(
                div()
                    .id("choice")
                    .debug_selector(|| "choice".into())
                    .child(self.choice.render(false, 2, cx)),
            )
            .child(
                div()
                    .id("readonly")
                    .debug_selector(|| "readonly".into())
                    .child(crate::ui::readonly_form_input("Project", cx)),
            )
    }
}

#[gpui::test]
fn form_controls_share_height_and_text_insets(cx: &mut TestAppContext) {
    let _ = crate::workspace::tests::build_workspace(cx);
    let window = cx.add_window(|window, cx| Probe {
        single: cx.new(|cx| crate::ui::InputState::new(window, cx).default_value("Name")),
        multi: cx.new(|cx| {
            crate::ui::TextareaState::new(window, cx)
                .auto_grow(2, 4)
                .default_value("First\nSecond")
        }),
        choice: Choice::new(
            vec![(true, "Project".into())],
            true,
            window,
            cx,
            |_, _, _| {},
        ),
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    let single = vcx.debug_bounds("single").unwrap();
    let multi = vcx.debug_bounds("multi").unwrap();
    assert_eq!(single.size.height, px(36.));
    assert_eq!(
        vcx.debug_bounds("choice").unwrap().size.height,
        single.size.height
    );
    assert_eq!(
        vcx.debug_bounds("readonly").unwrap().size.height,
        single.size.height
    );
    window
        .update(&mut vcx, |probe, _, cx| {
            let texts = [
                (probe.single.read(cx).text_bounds().unwrap(), single),
                (probe.multi.read(cx).text_bounds().unwrap(), multi),
            ];
            for (text, outer) in texts {
                assert_eq!(text.left() - outer.left(), px(10.));
                assert_eq!(text.top() - outer.top(), px(8.));
                assert_eq!(outer.bottom() - text.bottom(), px(8.));
            }
        })
        .unwrap();
}
