//! A text field for GPUI, which has none of its own: one line, or several
//! that wrap (see [`TextInput::multiline`]).
//!
//! Derived from the `input` example of GPUI 0.2.2 (`examples/input.rs`,
//! Copyright Zed Industries, Inc., Apache License 2.0). Changed here: the
//! text has a longest length and never holds a line break, a long text
//! scrolls so that the cursor stays in view and is clipped to the field,
//! Enter and every edit are told to the owner as events, and no range from
//! the platform or the owner is trusted to lie within the text.
//!
//! The owner creates the field with [`TextInput::new`], puts the entity into
//! its own element tree as a child (it draws the line of text only, the box
//! around it is the owner's), subscribes to [`InputEvent`] and calls
//! [`bind_keys`] once when the program starts. A field takes keys while it
//! has the focus: `window.focus(&field.focus_handle(cx))`.

mod text;

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, DispatchPhase, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, GlobalElementId, Hsla, InspectorElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine,
    actions, div, fill, hsla, point, prelude::*, px, relative, size,
};

/// The key context the bindings of [`bind_keys`] live in. The element a field
/// renders carries it, so the bindings hold while a field has the focus and
/// nowhere else.
pub const KEY_CONTEXT: &str = "TextInput";

/// The longest text of a field that was not told otherwise, in characters.
pub const DEFAULT_MAX_LEN: usize = 4000;

/// How wide the cursor is drawn.
const CURSOR_WIDTH: Pixels = px(2.);

actions!(
    schatter_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectToStart,
        SelectToEnd,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        Newline,
        Up,
        Down,
    ]
);

/// Registers the key bindings the field needs, in the key context
/// [`KEY_CONTEXT`]: backspace, delete, left, right, shift-left, shift-right,
/// home, end, shift-home, shift-end, ctrl-a, ctrl-c, ctrl-x, ctrl-v and
/// enter (on macOS also cmd-a, cmd-c, cmd-x, cmd-v). Call once at start.
pub fn bind_keys(cx: &mut App) {
    let context = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("shift-home", SelectToStart, context),
        KeyBinding::new("shift-end", SelectToEnd, context),
        KeyBinding::new("ctrl-a", SelectAll, context),
        KeyBinding::new("ctrl-c", Copy, context),
        KeyBinding::new("ctrl-x", Cut, context),
        KeyBinding::new("ctrl-v", Paste, context),
        KeyBinding::new("enter", Submit, context),
        KeyBinding::new("shift-enter", Newline, context),
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
    ]);
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-a", SelectAll, context),
            KeyBinding::new("cmd-c", Copy, context),
            KeyBinding::new("cmd-x", Cut, context),
            KeyBinding::new("cmd-v", Paste, context),
        ]);
    }
}

/// Colours of a field; `Default` suits a dark interface.
#[derive(Clone)]
pub struct InputStyle {
    /// The text.
    pub text: Hsla,
    /// The placeholder shown while the field is empty.
    pub placeholder: Hsla,
    /// The cursor.
    pub cursor: Hsla,
    /// What lies behind selected text; the text is drawn over it, so keep it
    /// translucent or well apart from `text`.
    pub selection: Hsla,
}

impl Default for InputStyle {
    fn default() -> Self {
        Self {
            text: hsla(0., 0., 0.92, 1.),
            placeholder: hsla(0., 0., 0.92, 0.4),
            cursor: hsla(0.58, 0.9, 0.65, 1.),
            selection: hsla(0.58, 0.9, 0.6, 0.35),
        }
    }
}

/// What a field tells whoever subscribed to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// Enter was pressed; the text at that moment. The field keeps the text:
    /// the owner clears it if that is what submitting means.
    Submit(String),
    /// The text changed, by the user or by [`TextInput::set_text`] and
    /// [`TextInput::clear`]. Read it with [`TextInput::text`].
    Changed,
    /// Up was pressed where the cursor cannot go further up (on the first
    /// line); Down, where it cannot go further down.
    Up,
    Down,
}

/// One line of a field of several, as last laid out: where it starts in
/// the text, its layout (wrapped), and how far down it begins.
#[derive(Clone)]
struct Para {
    start: usize,
    line: WrappedLine,
    top: Pixels,
}

/// A single-line text field. See the crate documentation for how to use one.
pub struct TextInput {
    focus_handle: FocusHandle,
    /// Never holds a line break or another control character, and never more
    /// than `max_len` characters: everything that goes in goes through
    /// [`text::replace`].
    content: String,
    placeholder: SharedString,
    style: InputStyle,
    max_len: usize,
    /// Bytes into `content`, on grapheme boundaries except while an input
    /// method composes.
    selected_range: Range<usize>,
    /// The cursor is at the start of the selection, not at its end.
    selection_reversed: bool,
    /// What an input method is composing.
    marked_range: Option<Range<usize>>,
    /// How far the text is moved left so that the cursor is in view.
    scroll_x: Pixels,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    /// Lines it may grow to before it scrolls; 1 is a field of one line,
    /// where line breaks become spaces.
    max_lines: usize,
    /// How far the lines are moved up so that the cursor is in view.
    scroll_y: Pixels,
    /// The lines as last laid out, and how many rows they took.
    paras: Vec<Para>,
    rows: usize,
    line_height: Pixels,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    /// Shows `placeholder` while the field is empty, from now on.
    pub fn set_placeholder(&mut self, placeholder: &str, cx: &mut Context<Self>) {
        let placeholder: SharedString = text::single_line(placeholder, DEFAULT_MAX_LEN).into();
        if placeholder != self.placeholder {
            self.placeholder = placeholder;
            cx.notify();
        }
    }

    /// An empty field that shows `placeholder` while it is empty.
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        let placeholder: SharedString = placeholder.into();
        Self {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            // A line break in it would be refused by the text system.
            placeholder: text::single_line(&placeholder, DEFAULT_MAX_LEN).into(),
            style: InputStyle::default(),
            max_len: DEFAULT_MAX_LEN,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            scroll_x: px(0.),
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            max_lines: 1,
            scroll_y: px(0.),
            paras: Vec::new(),
            rows: 1,
            line_height: px(20.),
        }
    }

    /// A field of several lines: Shift+Enter makes a new one, long lines
    /// wrap, and it grows to `lines` lines before it scrolls.
    pub fn multiline(mut self, lines: usize) -> Self {
        self.max_lines = lines.clamp(1, 50);
        self
    }

    fn is_multiline(&self) -> bool {
        self.max_lines > 1
    }

    /// The field in other colours.
    pub fn with_style(mut self, style: InputStyle) -> Self {
        self.style = style;
        self
    }

    /// Longest text in characters (default 4000). Typing or pasting beyond it
    /// is cut.
    pub fn with_max_len(mut self, max: usize) -> Self {
        self.max_len = max;
        let cut = text::clean(&self.content, max, self.is_multiline());
        if cut.len() != self.content.len() {
            self.content = cut;
            self.reset_selection(self.content.len());
        }
        self
    }

    /// The text as it stands, including what an input method is composing.
    pub fn text(&self) -> String {
        self.content.clone()
    }

    /// Replaces the whole text and puts the cursor at its end. Line breaks
    /// become spaces and what is beyond the longest length is cut. Emits
    /// [`InputEvent::Changed`] if the text is another than before.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let before = std::mem::take(&mut self.content);
        let keep_breaks = self.is_multiline();
        text::replace(&mut self.content, &(0..0), text, self.max_len, keep_breaks);
        self.reset_selection(self.content.len());
        if self.content != before {
            cx.emit(InputEvent::Changed);
        }
        cx.notify();
    }

    /// Where the cursor is, in bytes into [`TextInput::text`].
    pub fn cursor(&self) -> usize {
        self.cursor_offset()
    }

    /// The field in other colours, from now on.
    pub fn set_style(&mut self, style: InputStyle, cx: &mut Context<Self>) {
        self.style = style;
        cx.notify();
    }

    /// Empties the field. Emits [`InputEvent::Changed`] if it was not empty.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_text("", cx);
    }

    /// Cursor at `offset`, nothing selected, nothing being composed.
    fn reset_selection(&mut self, offset: usize) {
        let offset = text::snap(&self.content, offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.marked_range = None;
        self.is_selecting = false;
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(
                text::previous_boundary(&self.content, self.cursor_offset()),
                cx,
            );
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(text::next_boundary(&self.content, self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(
            text::previous_boundary(&self.content, self.cursor_offset()),
            cx,
        );
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(text::next_boundary(&self.content, self.cursor_offset()), cx);
    }

    fn select_to_start(&mut self, _: &SelectToStart, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_to_end(&mut self, _: &SelectToEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx)
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(
                text::previous_boundary(&self.content, self.cursor_offset()),
                cx,
            )
        }
        self.edit(self.selected_range.clone(), "", cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(text::next_boundary(&self.content, self.cursor_offset()), cx)
        }
        self.edit(self.selected_range.clone(), "", cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.edit(self.selected_range.clone(), &pasted, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(selected) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(selected) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected));
            self.edit(self.selected_range.clone(), "", cx);
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        // While an input method composes, Enter belongs to the composition.
        if self.marked_range.is_none() {
            cx.emit(InputEvent::Submit(self.content.clone()));
        }
    }

    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_multiline() && self.marked_range.is_none() {
            self.edit(self.selected_range.clone(), "\n", cx);
        }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, cx);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, cx);
    }

    /// Moves the cursor a row up or down; where there is none, tells the
    /// owner.
    fn vertical(&mut self, by: i32, cx: &mut Context<Self>) {
        let at = self.point_for(self.cursor_offset());
        let target = at.map(|p| p.y + self.line_height * (by as f32 + 0.5));
        let total = self.line_height * self.rows as f32;
        match (at, target) {
            (Some(p), Some(y)) if self.is_multiline() && y >= px(0.) && y < total => {
                let index = self.index_for_point(point(p.x, y));
                self.move_to(index, cx);
            }
            _ => cx.emit(if by < 0 {
                InputEvent::Up
            } else {
                InputEvent::Down
            }),
        }
    }

    /// Where the cursor at `offset` stands, from the top left of the text
    /// (several lines only).
    fn point_for(&self, offset: usize) -> Option<Point<Pixels>> {
        let para = self.paras.iter().rev().find(|p| p.start <= offset)?;
        let within = (offset - para.start).min(para.line.len());
        let p = para.line.position_for_index(within, self.line_height)?;
        Some(point(p.x, p.y + para.top))
    }

    /// The offset nearest a point from the top left of the text (several
    /// lines only).
    fn index_for_point(&self, at: Point<Pixels>) -> usize {
        let Some(para) = self
            .paras
            .iter()
            .rev()
            .find(|p| p.top <= at.y)
            .or(self.paras.first())
        else {
            return 0;
        };
        let local = point(at.x, at.y - para.top);
        let within = match para
            .line
            .closest_index_for_position(local, self.line_height)
        {
            Ok(i) | Err(i) => i,
        };
        text::snap(&self.content, para.start + within)
    }

    fn selected_text(&self) -> Option<String> {
        self.content
            .get(self.selected_range.clone())
            .filter(|selected| !selected.is_empty())
            .map(str::to_owned)
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    /// Called for every move of the mouse in the window while the field is
    /// drawn, so that a drag goes on outside the field.
    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.is_selecting {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // The button was let go where the field was not told.
            self.is_selecting = false;
            return;
        }
        self.select_to(self.index_for_mouse_position(event.position), cx);
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        if self.is_multiline() {
            let Some(bounds) = self.last_bounds.as_ref() else {
                return 0;
            };
            return self.index_for_point(point(
                position.x - bounds.left(),
                position.y - bounds.top() + self.scroll_y,
            ));
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        // The line drawn last may be the placeholder or an older text; an
        // index into it is brought into this one.
        let index = line.closest_index_for_x(position.x - bounds.left() + self.scroll_x);
        text::snap(&self.content, index)
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = text::snap(&self.content, offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = text::snap(&self.content, offset);
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        if self.selected_range.is_empty() {
            self.selection_reversed = false;
        }
        cx.notify()
    }

    /// Replaces `range` by what fits of `new_text`, leaves the cursor behind
    /// it and tells the owner if the text changed. Returns where the new text
    /// stands.
    fn edit(
        &mut self,
        range: Range<usize>,
        new_text: &str,
        cx: &mut Context<Self>,
    ) -> Range<usize> {
        let keep_breaks = self.is_multiline();
        let placed = text::replace(
            &mut self.content,
            &range,
            new_text,
            self.max_len,
            keep_breaks,
        );
        let changed = placed.is_some();
        let placed = placed.unwrap_or_else(|| {
            let range = text::clamp_range(&self.content, &range);
            range.start..range.start
        });
        self.selected_range = placed.end..placed.end;
        self.selection_reversed = false;
        self.marked_range = None;
        if changed {
            cx.emit(InputEvent::Changed);
        }
        cx.notify();
        placed
    }

    /// The range an input method means: the one it names, else what it is
    /// composing, else the selection.
    fn range_for_input(&self, range_utf16: Option<Range<usize>>) -> Range<usize> {
        range_utf16
            .as_ref()
            .map(|range_utf16| text::range_from_utf16(&self.content, range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = text::range_from_utf16(&self.content, &range_utf16);
        actual_range.replace(text::range_to_utf16(&self.content, &range));
        self.content.get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: text::range_to_utf16(&self.content, &self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| text::range_to_utf16(&self.content, range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_for_input(range_utf16);
        self.edit(range, new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_for_input(range_utf16);
        let placed = self.edit(range, new_text, cx);
        // The selection the input method asks for counts from the start of
        // its text, of which perhaps not all went in.
        if let (Some(selected_utf16), Some(marked)) =
            (new_selected_range_utf16, self.content.get(placed.clone()))
        {
            let selected = text::range_from_utf16(marked, &selected_utf16);
            self.selected_range = placed.start + selected.start..placed.start + selected.end;
        }
        self.marked_range = (!placed.is_empty()).then_some(placed);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = text::range_from_utf16(&self.content, &range_utf16);
        if self.is_multiline() {
            let start = self.point_for(range.start)?;
            let origin = point(
                bounds.left() + start.x,
                bounds.top() + start.y - self.scroll_y,
            );
            return Some(Bounds::new(origin, size(px(2.), self.line_height)));
        }
        let last_layout = self.last_layout.as_ref()?;
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(range.start) - self.scroll_x,
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(range.end) - self.scroll_x,
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        if self.content.is_empty() || !bounds.contains(&point) {
            return None;
        }
        if self.is_multiline() {
            let index = self.index_for_mouse_position(point);
            return Some(text::offset_to_utf16(&self.content, index));
        }
        let last_layout = self.last_layout.as_ref()?;
        let index = last_layout.index_for_x(point.x - bounds.left() + self.scroll_x)?;
        Some(text::offset_to_utf16(&self.content, index))
    }
}

/// The line of text itself: shapes it, keeps the cursor in view, clips what
/// does not fit and takes the platform's text input while focused.
struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    scroll_x: Pixels,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
    /// A field of several lines: its lines, how far they are scrolled,
    /// how many rows they take.
    paras: Vec<Para>,
    scroll_y: Pixels,
    rows: usize,
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let input = self.input.read(cx);
        let rows = if input.is_multiline() {
            input.rows.clamp(1, input.max_lines)
        } else {
            1
        };
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (window.line_height() * rows as f32).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let colors = input.style.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let text_style = window.text_style();

        let is_empty = input.content.is_empty();
        let (display_text, text_color): (SharedString, Hsla) = if is_empty {
            (input.placeholder.clone(), colors.placeholder)
        } else {
            (input.content.clone().into(), colors.text)
        };

        let run = TextRun {
            len: display_text.len(),
            font: text_style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // What an input method composes is underlined. The runs must add up
        // to the text, so the range is brought into it first.
        let marked_range = input
            .marked_range
            .as_ref()
            .filter(|_| !is_empty)
            .map(|range| text::clamp_range(&display_text, range));
        let runs: Vec<TextRun> = if let Some(marked_range) = marked_range {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = text_style.font_size.to_pixels(window.rem_size());
        if input.is_multiline() {
            return prepaint_lines(
                input,
                display_text,
                &runs,
                font_size,
                bounds,
                is_empty,
                selected_range,
                cursor,
                &colors,
                window,
            );
        }
        let mut scroll_x = input.scroll_x;
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        // Move the text so that the cursor is in the field, and no further
        // left than its end needs.
        let width = bounds.size.width;
        let (cursor_x, text_width) = if is_empty {
            (px(0.), px(0.))
        } else {
            (line.x_for_index(cursor), line.width)
        };
        if cursor_x - scroll_x > width - CURSOR_WIDTH {
            scroll_x = cursor_x - width + CURSOR_WIDTH;
        }
        if cursor_x < scroll_x {
            scroll_x = cursor_x;
        }
        scroll_x = scroll_x.min(text_width + CURSOR_WIDTH - width).max(px(0.));

        let (selection, cursor) = if selected_range.is_empty() || is_empty {
            (
                Vec::new(),
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_x - scroll_x, bounds.top()),
                        size(CURSOR_WIDTH, bounds.size.height),
                    ),
                    colors.cursor,
                )),
            )
        } else {
            (
                vec![fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(selected_range.start) - scroll_x,
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(selected_range.end) - scroll_x,
                            bounds.bottom(),
                        ),
                    ),
                    colors.selection,
                )],
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            scroll_x,
            cursor,
            selection,
            paras: Vec::new(),
            scroll_y: px(0.),
            rows: 1,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        let focused = focus_handle.is_focused(window);
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
            if phase == DispatchPhase::Bubble {
                input.update(cx, |input, cx| input.on_mouse_move(event, cx));
            }
        });

        let origin = point(bounds.left() - prepaint.scroll_x, bounds.top());
        let line_height = window.line_height();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if focused {
                for selection in prepaint.selection.drain(..) {
                    window.paint_quad(selection)
                }
            }
            // Fails only if a glyph cannot be drawn; the rest of the frame
            // is not given up for that.
            if let Some(line) = &prepaint.line {
                let _ = line.paint(origin, line_height, window, cx);
            }
            for para in &prepaint.paras {
                let at = point(bounds.left(), bounds.top() + para.top - prepaint.scroll_y);
                let _ = para
                    .line
                    .paint(at, line_height, TextAlign::Left, None, window, cx);
            }
            if focused && let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        });

        let line = prepaint.line.clone();
        let scroll_x = prepaint.scroll_x;
        let paras = std::mem::take(&mut prepaint.paras);
        let (scroll_y, rows) = (prepaint.scroll_y, prepaint.rows);
        self.input.update(cx, |input, cx| {
            input.last_layout = line;
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll_x;
            input.scroll_y = scroll_y;
            input.paras = paras;
            input.line_height = line_height;
            // Grown or shrunk: laid out again at its new height.
            if input.rows != rows {
                input.rows = rows;
                cx.notify();
            }
        });
    }
}

/// Lays out a field of several lines: each line of the text wrapped to
/// the width, the cursor kept in view, the selection as one quad a row.
#[allow(clippy::too_many_arguments)]
fn prepaint_lines(
    input: &TextInput,
    text: SharedString,
    runs: &[TextRun],
    font_size: Pixels,
    bounds: Bounds<Pixels>,
    is_empty: bool,
    selected: Range<usize>,
    cursor: usize,
    colors: &InputStyle,
    window: &mut Window,
) -> PrepaintState {
    let line_height = window.line_height();
    let wrap = (bounds.size.width - CURSOR_WIDTH).max(px(10.));
    let lines = window
        .text_system()
        .shape_text(text, font_size, runs, Some(wrap), None)
        .unwrap_or_default();
    let mut paras = Vec::new();
    let (mut start, mut top, mut rows) = (0usize, px(0.), 0usize);
    for line in lines {
        let len = line.len();
        let these = line.wrap_boundaries().len() + 1;
        paras.push(Para { start, line, top });
        start += len + 1;
        top += line_height * these as f32;
        rows += these;
    }
    let rows = rows.max(1);
    // Where something is, from the top left of the text.
    let at = |offset: usize| -> Point<Pixels> {
        let Some(para) = paras.iter().rev().find(|p| p.start <= offset) else {
            return point(px(0.), px(0.));
        };
        let within = (offset - para.start).min(para.line.len());
        para.line
            .position_for_index(within, line_height)
            .map_or(point(px(0.), para.top), |p| point(p.x, p.y + para.top))
    };
    let cursor_at = if is_empty {
        point(px(0.), px(0.))
    } else {
        at(cursor)
    };
    let mut scroll_y = input.scroll_y;
    let visible = bounds.size.height;
    if cursor_at.y + line_height - scroll_y > visible {
        scroll_y = cursor_at.y + line_height - visible;
    }
    if cursor_at.y < scroll_y {
        scroll_y = cursor_at.y;
    }
    scroll_y = scroll_y
        .min((line_height * rows as f32 - visible).max(px(0.)))
        .max(px(0.));
    let origin = point(bounds.left(), bounds.top() - scroll_y);
    let mut selection = Vec::new();
    let cursor_quad = if selected.is_empty() || is_empty {
        Some(fill(
            Bounds::new(
                point(origin.x + cursor_at.x, origin.y + cursor_at.y),
                size(CURSOR_WIDTH, line_height),
            ),
            colors.cursor,
        ))
    } else {
        let (from, to) = (at(selected.start), at(selected.end));
        let mut y = from.y;
        while y <= to.y {
            let left = if y == from.y { from.x } else { px(0.) };
            let right = if y == to.y { to.x } else { bounds.size.width };
            if right > left {
                selection.push(fill(
                    Bounds::from_corners(
                        point(origin.x + left, origin.y + y),
                        point(origin.x + right, origin.y + y + line_height),
                    ),
                    colors.selection,
                ));
            }
            y += line_height;
        }
        None
    };
    PrepaintState {
        line: None,
        scroll_x: px(0.),
        cursor: cursor_quad,
        selection,
        paras,
        scroll_y,
        rows,
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_to_start))
            .on_action(cx.listener(Self::select_to_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .child(TextElement { input: cx.entity() })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
