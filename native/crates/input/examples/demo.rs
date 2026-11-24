//! Two fields in boxes and, below them, what was submitted last.
//!
//! Prints `SUBMIT <field number> <text>` and `CHANGED <field number> <text>`
//! to stdout. Tab moves the focus from one field to the other. If the
//! environment variable `DEMO_CLIPBOARD` names a file, its content is put on
//! the clipboard at start, to try pasting where no other program can fill it.
//! Escape empties the field that has the focus and ctrl-r fills it with a text
//! of two lines, as an owner would with `clear` and `set_text`.
//! The second field takes at most twelve characters.

use gpui::{
    App, Application, Bounds, ClipboardItem, Context, Entity, Focusable, KeyBinding, MouseButton,
    Window, WindowBounds, WindowOptions, actions, div, prelude::*, px, rgb, size,
};
use schatter_input::{InputEvent, TextInput};

actions!(demo, [NextField, ClearField, FillField]);

struct Demo {
    fields: [Entity<TextInput>; 2],
    last: String,
}

impl Demo {
    fn new(cx: &mut Context<Self>) -> Self {
        let fields = [
            cx.new(|cx| TextInput::new(cx, "Write a message")),
            cx.new(|cx| TextInput::new(cx, "At most twelve").with_max_len(12)),
        ];
        for (index, field) in fields.iter().enumerate() {
            let number = index + 1;
            cx.subscribe(field, move |demo: &mut Self, field, event, cx| {
                match event {
                    InputEvent::Submit(text) => {
                        println!("SUBMIT {number} {text}");
                        demo.last = format!("Field {number} submitted: {text}");
                    }
                    InputEvent::Changed => println!("CHANGED {number} {}", field.read(cx).text()),
                    InputEvent::Up | InputEvent::Down => {}
                }
                cx.notify();
            })
            .detach();
        }
        Self {
            fields,
            last: "Nothing submitted yet".into(),
        }
    }

    fn next_field(&mut self, _: &NextField, window: &mut Window, cx: &mut Context<Self>) {
        let first_has_focus = self.fields[0].focus_handle(cx).is_focused(window);
        let next = &self.fields[usize::from(first_has_focus)];
        window.focus(&next.focus_handle(cx));
    }

    fn focused(&self, window: &Window, cx: &App) -> &Entity<TextInput> {
        let second_has_focus = self.fields[1].focus_handle(cx).is_focused(window);
        &self.fields[usize::from(second_has_focus)]
    }

    fn clear_field(&mut self, _: &ClearField, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.focused(window, cx).clone();
        field.update(cx, |field, cx| field.clear(cx));
    }

    fn fill_field(&mut self, _: &FillField, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.focused(window, cx).clone();
        field.update(cx, |field, cx| field.set_text("set by\nthe owner", cx));
    }

    /// A field in its box. A click anywhere in the box focuses the field.
    fn boxed(&self, index: usize, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = self.fields[index].clone();
        let handle = field.focus_handle(cx);
        let border = if handle.is_focused(window) {
            rgb(0x5b9bd5)
        } else {
            rgb(0x45475a)
        };
        div()
            .flex()
            .w(px(420.))
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(border)
            .bg(rgb(0x181825))
            .on_mouse_down(MouseButton::Left, move |_, window, _| window.focus(&handle))
            .child(field)
    }
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("Demo")
            .on_action(cx.listener(Self::next_field))
            .on_action(cx.listener(Self::clear_field))
            .on_action(cx.listener(Self::fill_field))
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .bg(rgb(0x1e1e2e))
            .text_color(rgb(0xcdd6f4))
            .text_size(px(18.))
            .line_height(px(26.))
            .child(self.boxed(0, window, cx))
            .child(self.boxed(1, window, cx))
            .child(self.last.clone())
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        schatter_input::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("tab", NextField, Some("Demo")),
            KeyBinding::new("escape", ClearField, Some("Demo")),
            KeyBinding::new("ctrl-r", FillField, Some("Demo")),
        ]);
        if let Some(text) = std::env::var_os("DEMO_CLIPBOARD")
            .and_then(|path| std::fs::read(path).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }

        let bounds = Bounds::centered(None, size(px(520.), px(260.)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(Demo::new),
            )
            .expect("a window");
        window
            .update(cx, |demo, window, cx| {
                window.focus(&demo.fields[0].focus_handle(cx));
                cx.activate(true);
            })
            .expect("the window just opened");
        cx.on_window_closed(|cx| cx.quit()).detach();
    });
}
