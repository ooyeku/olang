//! The retained tree a window draws: keyed nodes positioned by the
//! program (a UI framework's layout runs in olang), their styles, their
//! accessibility, and the patch operations `gui.apply` takes.
//!
//! A node's `rect` is relative to its parent's content origin — the
//! parent's top-left, moved by the parent's scroll offset — so a
//! subtree moves or scrolls without its children being re-sent.

use super::text::{Align, Color, Font};
use super::values::*;
use crate::ast::Value;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Style {
    pub bg: Option<Color>,
    pub border: Option<Color>,
    pub border_width: f32,
    /// top-left, top-right, bottom-right, bottom-left.
    pub radius: [f32; 4],
    pub color: Color,
    pub font: Font,
    pub align: Align,
    /// Vertical placement of a text in its content box.
    pub valign: Align,
    pub wrap: bool,
    /// One line cut to its box with an ellipsis when it does not fit.
    pub truncate: bool,
    /// top, right, bottom, left.
    pub pad: [f32; 4],
    pub clip: bool,
    pub opacity: f32,
    /// The caret and the selection of an editable node.
    pub caret: Color,
    pub selection: Color,
    pub placeholder: Color,
    /// A focus ring drawn by the engine when the node has focus and no
    /// `focus` variant of its own; `None` turns it off.
    pub focus_ring: Option<Color>,
    /// The `hover` look applies while the pointer is over an ancestor too
    /// (a tab's close button shown while the pointer is over its tab).
    pub group_hover: bool,
    /// `visible: false`: the node and what is in it are neither drawn nor
    /// under the pointer (they keep their place). Set in a variant, it
    /// changes with no turn of the program: `visible: false, group_hover:
    /// true, hover: #{ visible: true }` shows a row's controls while the
    /// pointer is on the row (OL-269).
    pub visible: bool,
    /// How the node moves when a frame changes it, comes and goes
    /// (motion.rs).
    pub transition: Option<Arc<super::motion::Transition>>,
    /// `corner: "continuous"`: the corners are Apple's continuous curve
    /// (a squircle's: curvature eased in from the straight edge) rather
    /// than quarter circles; `"round"` quarter circles; unsaid, the
    /// window's choice (`gui.set(h, #{ corner })`). `continuous` is what
    /// is drawn ([`Scene::effective_style`] decides it).
    pub corner: Option<bool>,
    pub continuous: bool,
    /// A drop shadow under the box (an analytic Gaussian of its shape).
    pub shadow: Option<Shadow>,
    /// A material behind the box: what is under it blurred, then the
    /// box's own `bg` (translucent) over it; `window`: the desktop behind
    /// the window, through the box.
    pub material: Option<Material>,
}

/// A box's shadow: `color`, `blur` (the CSS blur radius: twice the
/// Gaussian's sigma), offset `x`, `y`, and `spread` (the shape grown).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Color,
    pub blur: f32,
    pub x: f32,
    pub y: f32,
    pub spread: f32,
}

/// What macOS draws behind a translucent surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Sidebar,
    Popover,
    Sheet,
    Hud,
    /// The desktop behind the window, seen through the box (a sidebar's
    /// vibrancy: the window's backdrop view, macOS's `.sidebar` material
    /// blending behind the window); where the window cannot show it, the
    /// box's `bg`, opaque.
    Window,
}

impl Material {
    pub fn parse(t: &str) -> Option<Material> {
        Some(match t {
            "sidebar" => Material::Sidebar,
            "popover" => Material::Popover,
            "sheet" => Material::Sheet,
            "hud" => Material::Hud,
            "window" => Material::Window,
            _ => return None,
        })
    }

    /// The blur's radius in logical pixels (the Gaussian's sigma is half).
    pub fn blur(self) -> f32 {
        match self {
            Material::Sidebar => 40.0,
            Material::Popover => 30.0,
            Material::Sheet => 30.0,
            Material::Hud => 24.0,
            // the window server's blur, not the engine's
            Material::Window => 0.0,
        }
    }
}

pub const DEFAULT_FG: Color = [24, 24, 27, 255];
pub const DEFAULT_ACCENT: Color = [37, 99, 235, 255];

impl Default for Style {
    fn default() -> Self {
        Style {
            bg: None,
            border: None,
            border_width: 0.0,
            radius: [0.0; 4],
            color: DEFAULT_FG,
            font: Font::default(),
            align: Align::Start,
            valign: Align::Start,
            wrap: false,
            truncate: false,
            pad: [0.0; 4],
            clip: false,
            opacity: 1.0,
            caret: DEFAULT_FG,
            selection: [37, 99, 235, 64],
            placeholder: [113, 113, 122, 255],
            focus_ring: Some(DEFAULT_ACCENT),
            group_hover: false,
            visible: true,
            transition: None,
            corner: None,
            continuous: false,
            shadow: None,
            material: None,
        }
    }
}

const STYLE_KEYS: &[&str] = &[
    "bg",
    "border",
    "border_width",
    "radius",
    "color",
    "font",
    "size",
    "weight",
    "italic",
    "line_height",
    "ligatures",
    "spans",
    "align",
    "valign",
    "wrap",
    "truncate",
    "pad",
    "clip",
    "opacity",
    "caret",
    "selection",
    "placeholder_color",
    "focus_ring",
    "group_hover",
    "visible",
    "transition",
    "corner",
    "shadow",
    "material",
    "hover",
    "pressed",
    "focus",
];

impl Style {
    /// Apply a style map's properties over this style.
    pub fn apply(&mut self, m: &Value, what: &str) -> Res<()> {
        if let Some(f) = fields(m) {
            for k in f.keys() {
                if !STYLE_KEYS.contains(&k.as_str()) {
                    return Err(format!(
                        "{what}: unknown style \"{k}\" (the styles are {})",
                        STYLE_KEYS.join(", ")
                    ));
                }
            }
        } else {
            return Err(format!("{what}: a style must be a map"));
        }
        if let Some(Value::String(t)) = get(m, "bg")
            && t.as_str() == "none"
        {
            self.bg = None;
        } else if let Some(c) = get_color(m, "bg", what)? {
            self.bg = Some(c);
        }
        if let Some(c) = get_color(m, "border", what)? {
            self.border = Some(c);
        }
        if let Some(n) = get_num(m, "border_width", what)? {
            self.border_width = n.max(0.0);
        }
        if let Some(r) = get_sides(m, "radius", what)? {
            self.radius = r;
        }
        if let Some(c) = get_color(m, "color", what)? {
            self.color = c;
        }
        if let Some(f) = get_str(m, "font", what)? {
            self.font.family = f.to_string();
        }
        if let Some(n) = get_num(m, "size", what)? {
            self.font.size = n.max(1.0);
        }
        if let Some(n) = get_num(m, "weight", what)? {
            self.font.weight = n.clamp(1.0, 1000.0);
        }
        if let Some(b) = get_bool(m, "italic", what)? {
            self.font.italic = b;
        }
        if let Some(n) = get_num(m, "line_height", what)? {
            self.font.line_height = n.max(0.0);
        }
        if let Some(b) = get_bool(m, "ligatures", what)? {
            self.font.ligatures = b;
        }
        if let Some(Value::List(l)) = get(m, "spans") {
            let mut v = Vec::new();
            for sp in l.iter() {
                if let Value::Tuple(t) = sp
                    && t.len() >= 3
                    && let (Some(a), Some(b)) = (num(&t[0]), num(&t[1]))
                    && b > a
                {
                    v.push((a as usize, b as usize, super::rich::SpanStyle::parse(&t[2])));
                }
            }
            self.font.spans = if v.is_empty() {
                None
            } else {
                Some(Arc::new(v))
            };
        }
        if let Some(a) = get_str(m, "align", what)? {
            self.align = Align::parse(a)
                .ok_or_else(|| format!("{what}: \"align\" is start, center, or end"))?;
        }
        if let Some(a) = get_str(m, "valign", what)? {
            self.valign = Align::parse(a)
                .ok_or_else(|| format!("{what}: \"valign\" is start, center, or end"))?;
        }
        if let Some(b) = get_bool(m, "truncate", what)? {
            self.truncate = b;
        }
        if let Some(b) = get_bool(m, "wrap", what)? {
            self.wrap = b;
        }
        if let Some(p) = get_sides(m, "pad", what)? {
            self.pad = p;
        }
        if let Some(b) = get_bool(m, "group_hover", what)? {
            self.group_hover = b;
        }
        if let Some(b) = get_bool(m, "visible", what)? {
            self.visible = b;
        }
        if let Some(c) = get_str(m, "corner", what)? {
            self.corner = Some(match c {
                "continuous" => true,
                "round" => false,
                _ => return Err(format!("{what}: \"corner\" is round or continuous")),
            });
        }
        match get(m, "shadow") {
            None => {}
            Some(Value::Unit) | Some(Value::Boolean(false)) => self.shadow = None,
            Some(v) => {
                let w = format!("{what}: \"shadow\"");
                if fields(v).is_none() {
                    return Err(format!("{w} is a map: color, blur, x, y, spread"));
                }
                let color = get_color(v, "color", &w)?.unwrap_or([0, 0, 0, 64]);
                self.shadow = Some(Shadow {
                    color,
                    blur: get_num(v, "blur", &w)?.unwrap_or(0.0).max(0.0),
                    x: get_num(v, "x", &w)?.unwrap_or(0.0),
                    y: get_num(v, "y", &w)?.unwrap_or(0.0),
                    spread: get_num(v, "spread", &w)?.unwrap_or(0.0),
                });
            }
        }
        match get(m, "material") {
            None => {}
            Some(Value::Unit) | Some(Value::Boolean(false)) => self.material = None,
            Some(_) => {
                let t = get_str(m, "material", what)?.unwrap_or("");
                self.material = Some(Material::parse(t).ok_or_else(|| {
                    format!("{what}: \"material\" is sidebar, popover, sheet, hud or window")
                })?);
            }
        }
        if let Some(b) = get_bool(m, "clip", what)? {
            self.clip = b;
        }
        if let Some(n) = get_num(m, "opacity", what)? {
            self.opacity = n.clamp(0.0, 1.0);
        }
        if let Some(c) = get_color(m, "caret", what)? {
            self.caret = c;
        }
        if let Some(c) = get_color(m, "selection", what)? {
            self.selection = c;
        }
        if let Some(c) = get_color(m, "placeholder_color", what)? {
            self.placeholder = c;
        }
        if let Some(v) = get(m, "transition") {
            self.transition = Some(super::motion::parse(v, what)?);
        }
        match get(m, "focus_ring") {
            Some(Value::Boolean(false)) => self.focus_ring = None,
            Some(_) => self.focus_ring = get_color(m, "focus_ring", what)?,
            None => {}
        }
        Ok(())
    }
}

/// What an editable node is.
#[derive(Clone, Debug, Default)]
pub struct EditProps {
    /// Shared with the program's value (no copy of a large text; a value
    /// the field reported earlier is known by its identity).
    pub value: std::sync::Arc<String>,
    pub multiline: bool,
    pub placeholder: String,
    pub secure: bool,
    /// The edit revision the program last saw (from a `changed` event),
    /// so a value it has not yet caught up with is not taken for a reset.
    pub rev: Option<i64>,
    /// Plain keys the field hands to the program instead of editing with
    /// them (a completion's up and down, its tab): `"up"`, `"down"`, `"tab"`.
    pub pass_keys: Vec<String>,
    /// A styled field (`rich.rs`): paragraphs laid out each on its own,
    /// `spans` a list per line of `(start, end, style)`, `styles` the looks.
    pub rich: bool,
    pub spans: Option<Value>,
    pub styles: Option<Value>,
    /// The program's selection `(anchor, focus, seq)`: applied when `seq`
    /// is new.
    pub select: Option<(i64, i64, i64)>,
    /// The field keeps its own undo; `false` hands ⌘Z and ⌘⇧Z to the
    /// program.
    pub undo: bool,
    /// Report moves of the selection (`select` events).
    pub report: bool,
    /// A code editor's gutter (`rich.rs` `Gutter`): line numbers and a
    /// mark column, drawn in the field's left padding.
    pub gutter: Option<Value>,
    /// Ranges drawn over the text without restyling it: `(line, start,
    /// end, style)`, characters within the line, `style` one of `styles`
    /// (its `bg` behind, its `underline` under, in its `color`).
    pub decorations: Option<Value>,
    /// `(line, seq)`: scroll so the line is the first in view, when `seq`
    /// is new.
    pub scroll_to: Option<(i64, i64)>,
    /// Lenses (`rich.rs` `Lens`): bands of drawn content under lines.
    pub lenses: Option<Value>,
    /// Say the character the pointer rests on (`hover` events).
    pub hover: bool,
    /// Further carets (`rich.rs` `carets`), end-of-line texts (`eol`),
    /// sticky scroll (`sticky`), rulers (`#{ cols, color }`), and
    /// whether lines wrap (`wrap`, true by default).
    pub carets: Option<Value>,
    pub eol: Option<Value>,
    pub sticky: Option<Value>,
    pub rulers: Option<Value>,
    pub wrap: bool,
    /// Read, selected and copied, never edited.
    pub readonly: bool,
    /// Misspelled words underlined (the platform's spell checker), off
    /// unless asked: code and data are not prose.
    pub spellcheck: bool,
    /// How many lines the first line in view moves before it is said.
    pub band: Option<usize>,
    /// Marks on the scroll bar's track: `(line, colour)` (a problem, a
    /// find's match).
    pub track: Option<Value>,
    /// How far past its last line the text scrolls, a share of the view
    /// (0: the last line at the bottom).
    pub past_end: f32,
    /// A `scroll_to` eases to its line rather than jumping there.
    pub glide: bool,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub key: String,
    pub parent: Option<String>,
    pub children: Vec<String>,
    pub role: String,
    /// x, y, width, height — logical pixels, relative to the parent's
    /// content origin.
    pub rect: [f32; 4],
    pub style: Style,
    /// The raw maps of the `hover`, `pressed`, and `focus` variants,
    /// applied over `style` while the node is in that state.
    pub variants: [Option<Value>; 3],
    pub text: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub focusable: bool,
    pub disabled: bool,
    pub checked: Option<bool>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    /// A value for assistive output (a slider's number, a progress).
    pub value: Option<String>,
    pub numeric: Option<[f32; 3]>,
    pub edit: Option<EditProps>,
    pub scrollable: bool,
    /// The scroll offset, owned by the engine (the wheel moves it).
    pub offset: (f32, f32),
    pub level: Option<u32>,
    pub live: Option<String>,
    /// The size of what a scrolling node scrolls through, when it is
    /// larger than its children reach: a virtualized list lays out only
    /// the rows on screen but scrolls through all of them.
    pub content: Option<(f32, f32)>,
    /// A modal layer (a dialog, a popover, a menu): while it is in the
    /// tree, the pointer and the focus stay inside the topmost one.
    pub modal: bool,
    /// The pointer finds this node before its siblings, wherever it sits
    /// among them (a divider whose target reaches over the panes beside
    /// it); reading and focus keep its place in the tree.
    pub grab: bool,
    /// Drawn but not said: left out of the accessibility tree (a chevron,
    /// a checkbox's tick, an icon beside a named control).
    pub decorative: bool,
    /// Drawn but never under the pointer: the pointer finds what is
    /// beneath it (a dragged item's image following the pointer, a drop
    /// target's outline).
    pub inert: bool,
    /// `drag: "window"`: a press here moves the window and a double press
    /// zooms it, as a title bar does (a unified title bar's own row). A
    /// control inside it keeps its press.
    pub drags_window: bool,
    /// Assistive actions of the node's own, by label ("Move right"): the
    /// platform lists them beside its standard actions, and choosing one
    /// sends an `a11y` event with `action: "custom"` and its index.
    pub actions: Vec<String>,
    /// A canvas's drawing operations (canvas.rs).
    pub draw: Option<Value>,
    /// It hears the wheel and the pinch itself (a canvas that pans and
    /// zooms): the window sends `wheel` and `pinch` events for it rather
    /// than scrolling what is around it.
    pub wheel: bool,
    /// It hears only the wheel's sideways part (lines that scroll across
    /// together, inside a list that scrolls down): the window sends a
    /// `wheel` event with `dx` for it, and the rest scrolls what is
    /// around it.
    pub wheel_x: bool,
    /// The node that stands for this one's focus to assistive output (its
    /// active descendant): a canvas's focused shape, said by an element
    /// placed over it.
    pub active: Option<String>,
    /// An image's source: a file's path or its Bytes (PNG, JPEG, WebP,
    /// GIF, SVG: picture.rs); and how it fits its box ("contain", the
    /// default, "cover", "fill", or "none": its own size, one image
    /// pixel to one display pixel, from the top left).
    pub image: Option<Value>,
    pub fit: String,
    /// It takes the keyboard as it is (a terminal): Tab is its own, and
    /// the input method's text comes to it as `text` and `preedit`
    /// events, its candidates at `ime_area` (its own pixels).
    pub input: bool,
    pub ime_area: Option<[f32; 4]>,
    /// Where the node stands in its set, 0-based, and the set's size: a
    /// virtualized list's row (only the rows on screen are nodes, so
    /// their order among their siblings is not their place), a table's
    /// row, a tree's item among its own siblings. Assistive output says
    /// "3 of 1,200"; without it the place is counted from the tree.
    pub pos: Option<(u32, u32)>,
}

pub const HOVER: usize = 0;
pub const PRESSED: usize = 1;
pub const FOCUS: usize = 2;

/// The roles a node may have; assistive output and default behaviour
/// (what activates, what takes focus) follow from it.
pub const ROLES: &[&str] = &[
    "window",
    "group",
    "text",
    "heading",
    "image",
    "button",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "input",
    "textarea",
    "search",
    "list",
    "listitem",
    "table",
    "row",
    "cell",
    "columnheader",
    "tree",
    "treeitem",
    "tablist",
    "tab",
    "tabpanel",
    "dialog",
    "menu",
    "menuitem",
    "tooltip",
    "status",
    "log",
    "alert",
    "progressbar",
    "region",
    "link",
    "separator",
    "figure",
    // landmarks: the parts of a window VoiceOver's rotor jumps between
    "navigation",
    "main",
    "banner",
    "complementary",
    "contentinfo",
    "form",
    // a table whose cells are its controls, its rows' headers, a band of
    // rows (a table's header row, its body)
    "grid",
    "rowheader",
    "rowgroup",
    // a number set by − and + (a stepper), a measure (not a task's
    // progress), a band of controls, a set of radios
    "spinbutton",
    "meter",
    "toolbar",
    "radiogroup",
];

/// A role a pointer or Enter/Space activates.
pub fn activates(role: &str) -> bool {
    matches!(
        role,
        "button"
            | "checkbox"
            | "radio"
            | "switch"
            | "tab"
            | "menuitem"
            | "link"
            | "listitem"
            | "treeitem"
            | "row"
            | "columnheader"
    )
}

/// A role that takes focus unless told otherwise.
pub fn focusable_by_default(role: &str) -> bool {
    matches!(
        role,
        "button"
            | "checkbox"
            | "radio"
            | "switch"
            | "slider"
            | "input"
            | "textarea"
            | "search"
            | "tab"
            | "menuitem"
            | "link"
            | "list"
            | "table"
            | "tree"
            | "grid"
            | "spinbutton"
    )
}

const NODE_KEYS: &[&str] = &[
    "op",
    "key",
    "parent",
    "index",
    "role",
    "box",
    "style",
    "text",
    "name",
    "description",
    "focusable",
    "disabled",
    "checked",
    "selected",
    "expanded",
    "value",
    "range",
    "edit",
    "scroll",
    "level",
    "live",
    "content",
    "modal",
    "grab",
    "decorative",
    "inert",
    "drag",
    "actions",
    "draw",
    "wheel",
    "wheel_x",
    "active",
    "image",
    "fit",
    "input",
    "ime_area",
    "pos",
];

#[derive(Default)]
pub struct Scene {
    pub nodes: HashMap<String, Node>,
    pub root: Option<String>,
    pub focus: Option<String>,
    /// Whether the focus is shown on a control that is not a text field:
    /// after a key, not after a press of the pointer (a text field always
    /// shows it, as the platform's do).
    pub focus_visible: bool,
    pub hover: Option<String>,
    pub pressed: Option<String>,
    /// Rounded boxes whose style says no `corner` are continuous
    /// (`gui.set(h, #{ corner: "continuous" })`).
    pub continuous: bool,
}

/// What applying a patch changed, for the window to act on.
#[derive(Default)]
pub struct Applied {
    pub removed: Vec<String>,
    pub edits: Vec<String>,
    pub focus_set: bool,
}

/// A patch's operation read and checked on its own, without the scene:
/// `gui.apply` reads a patch before it takes the window's lock, which it
/// then holds only to put the operations in place.
pub enum Op {
    Node(Box<NodeOp>),
    Remove(String),
    Focus(Option<String>),
    Scroll(String, (f32, f32)),
    Clear,
}

/// A node operation: what its place in the tree is checked by, and the
/// node itself — or the error reading it met, said only once its place
/// was checked (an operation is refused for its parent first, as it
/// always was).
pub struct NodeOp {
    key: String,
    parent: Option<String>,
    node: Res<Node>,
    index: Res<Option<usize>>,
}

/// A patch read: its operations in order, up to the first one refused,
/// and that refusal (the operations before it are still applied).
pub struct Parsed {
    ops: Vec<Op>,
    error: Option<String>,
}

impl Scene {
    pub fn apply(&mut self, ops: &Value, out: &mut Applied) -> Res<()> {
        self.apply_parsed(Scene::parse(ops), out)
    }

    /// Read a patch: everything about each operation that does not need
    /// the scene.
    pub fn parse(ops: &Value) -> Parsed {
        let items: &[Value] = match ops {
            Value::List(l) => l,
            _ => {
                return Parsed {
                    ops: Vec::new(),
                    error: Some("gui.apply: the patch must be a list of operations".into()),
                };
            }
        };
        let mut out = Vec::with_capacity(items.len());
        for (i, op) in items.iter().enumerate() {
            let what = format!("gui.apply: operation {}", i + 1);
            match Scene::parse_op(op, &what) {
                Ok(o) => out.push(o),
                Err(e) => {
                    return Parsed {
                        ops: out,
                        error: Some(e),
                    };
                }
            }
        }
        Parsed {
            ops: out,
            error: None,
        }
    }

    fn parse_op(op: &Value, what: &str) -> Res<Op> {
        let kind = get_str(op, "op", what)?.unwrap_or("node");
        Ok(match kind {
            "node" => Op::Node(Box::new(Scene::parse_node(op, what)?)),
            "remove" => {
                let key = get_str(op, "key", what)?
                    .ok_or_else(|| format!("{what}: \"remove\" needs a \"key\""))?;
                Op::Remove(key.to_string())
            }
            "focus" => Op::Focus(get_str(op, "key", what)?.map(str::to_string)),
            "scroll" => {
                let key = get_str(op, "key", what)?
                    .ok_or_else(|| format!("{what}: \"scroll\" needs a \"key\""))?;
                let to = get_pair(op, "to", what)?.unwrap_or((0.0, 0.0));
                Op::Scroll(key.to_string(), to)
            }
            "clear" => Op::Clear,
            other => {
                return Err(format!(
                    "{what}: unknown op \"{other}\" (node, remove, focus, scroll, clear)"
                ));
            }
        })
    }

    /// Put a read patch in place, in order; the first operation the scene
    /// refuses (or the one the reading refused) ends it.
    pub fn apply_parsed(&mut self, parsed: Parsed, out: &mut Applied) -> Res<()> {
        for (i, op) in parsed.ops.into_iter().enumerate() {
            let what = format!("gui.apply: operation {}", i + 1);
            match op {
                Op::Node(n) => self.upsert(*n, &what, out)?,
                Op::Remove(key) => self.remove(&key, out),
                Op::Focus(key) => {
                    if let Some(k) = &key
                        && !self.nodes.contains_key(k)
                    {
                        return Err(format!("{what}: no node \"{k}\" to focus"));
                    }
                    self.focus = key;
                    out.focus_set = true;
                }
                Op::Scroll(key, to) => {
                    let node = self
                        .nodes
                        .get_mut(&key)
                        .ok_or_else(|| format!("{what}: no node \"{key}\""))?;
                    node.offset = to;
                    self.clamp_scroll(&key);
                }
                Op::Clear => {
                    let keys: Vec<String> = self.nodes.keys().cloned().collect();
                    out.removed.extend(keys);
                    *self = Scene::default();
                }
            }
        }
        match parsed.error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// A node operation read: its key, role and parent at once (a
    /// refusal there ends the patch), the rest kept with its refusal.
    fn parse_node(op: &Value, what: &str) -> Res<NodeOp> {
        if let Some(f) = fields(op) {
            for k in f.keys() {
                if !NODE_KEYS.contains(&k.as_str()) {
                    return Err(format!(
                        "{what}: unknown field \"{k}\" (the fields are {})",
                        NODE_KEYS.join(", ")
                    ));
                }
            }
        } else {
            return Err(format!("{what}: an operation must be a map"));
        }
        let key = get_str(op, "key", what)?
            .ok_or_else(|| format!("{what}: a node needs a \"key\""))?
            .to_string();
        let role = get_str(op, "role", what)?.unwrap_or("group").to_string();
        if !ROLES.contains(&role.as_str()) {
            return Err(format!(
                "{what}: unknown role \"{role}\" (the roles are {})",
                ROLES.join(", ")
            ));
        }
        let parent = get_str(op, "parent", what)?.map(str::to_string);
        let node = Scene::read_node(op, what, &key, &role, &parent);
        let index = get_num(op, "index", what).map(|n| n.map(|n| n.max(0.0) as usize));
        Ok(NodeOp {
            key,
            parent,
            node,
            index,
        })
    }

    /// The node an operation describes (its children and scroll offset
    /// are the scene's, filled in as it is put in place).
    fn read_node(
        op: &Value,
        what: &str,
        key: &str,
        role: &str,
        parent: &Option<String>,
    ) -> Res<Node> {
        let key = key.to_string();
        let role = role.to_string();
        let rect = get_rect(op, "box", what)?.unwrap_or([0.0; 4]);
        let mut style = Style::default();
        let mut variants: [Option<Value>; 3] = [None, None, None];
        if let Some(st) = get(op, "style") {
            style.apply(st, what)?;
            for (i, name) in ["hover", "pressed", "focus"].iter().enumerate() {
                if let Some(v) = get(st, name) {
                    // Validate now, so a typo fails at the patch, not at
                    // the first hover.
                    style.clone().apply(v, &format!("{what}: style.{name}"))?;
                    variants[i] = Some(v.clone());
                }
            }
        }
        let edit = match get(op, "edit") {
            None => None,
            Some(e) => Some(EditProps {
                value: match get(e, "value") {
                    Some(Value::String(v)) => v.clone(),
                    None | Some(Value::Unit) => std::sync::Arc::new(String::new()),
                    Some(_) => return Err(format!("{what}: \"value\" must be a string")),
                },
                multiline: get_bool(e, "multiline", what)?.unwrap_or(role == "textarea"),
                placeholder: get_str(e, "placeholder", what)?.unwrap_or("").to_string(),
                secure: get_bool(e, "secure", what)?.unwrap_or(false),
                rev: get_num(e, "rev", what)?.map(|n| n as i64),
                pass_keys: match get(e, "pass_keys") {
                    Some(Value::List(l)) => l
                        .iter()
                        .filter_map(|k| {
                            if let Value::String(s) = k {
                                Some(s.as_str().to_string())
                            } else {
                                None
                            }
                        })
                        .collect(),
                    _ => Vec::new(),
                },
                rich: get_bool(e, "rich", what)?.unwrap_or(false),
                spans: get(e, "spans").cloned(),
                styles: get(e, "styles").cloned(),
                select: match get(e, "select") {
                    Some(v) => nums(v)
                        .filter(|n| n.len() >= 3)
                        .map(|n| (n[0] as i64, n[1] as i64, n[2] as i64)),
                    None => None,
                },
                undo: get_bool(e, "undo", what)?.unwrap_or(true),
                report: get_bool(e, "report", what)?.unwrap_or(false),
                gutter: get(e, "gutter").cloned(),
                decorations: get(e, "decorations").cloned(),
                lenses: get(e, "lenses").cloned(),
                hover: get_bool(e, "hover", what)?.unwrap_or(false),
                carets: get(e, "carets").cloned(),
                eol: get(e, "eol").cloned(),
                sticky: get(e, "sticky").cloned(),
                rulers: get(e, "rulers").cloned(),
                wrap: get_bool(e, "wrap", what)?.unwrap_or(true),
                readonly: get_bool(e, "readonly", what)?.unwrap_or(false),
                spellcheck: get_bool(e, "spellcheck", what)?.unwrap_or(false),
                track: get(e, "track").cloned(),
                past_end: get_num(e, "past_end", what)?.unwrap_or(0.0).clamp(0.0, 1.0) as f32,
                glide: get_bool(e, "glide", what)?.unwrap_or(false),
                band: get(e, "band").and_then(|v| match v {
                    Value::Integer(i) if *i > 0 => Some(*i as usize),
                    _ => None,
                }),
                scroll_to: match get(e, "scroll_to") {
                    Some(v) => nums(v)
                        .filter(|n| n.len() >= 2)
                        .map(|n| (n[0] as i64, n[1] as i64)),
                    None => None,
                },
            }),
        };
        let numeric = match get(op, "range") {
            None => None,
            Some(r) => match nums(r).as_deref() {
                Some([v, lo, hi]) => Some([*v, *lo, *hi]),
                _ => return Err(format!("{what}: \"range\" is (value, min, max)")),
            },
        };
        let focusable = get_bool(op, "focusable", what)?
            .unwrap_or_else(|| focusable_by_default(&role) || edit.is_some());
        let value_str = match get(op, "value") {
            None => None,
            Some(Value::String(t)) => Some(t.to_string()),
            Some(other) => Some(format!("{}", other)),
        };
        let node = Node {
            key: key.clone(),
            parent: parent.clone(),
            children: Vec::new(),
            role: role.clone(),
            rect,
            style,
            variants,
            text: get_str(op, "text", what)?.map(str::to_string),
            name: get_str(op, "name", what)?.map(str::to_string),
            description: get_str(op, "description", what)?.map(str::to_string),
            focusable,
            disabled: get_bool(op, "disabled", what)?.unwrap_or(false),
            checked: get_bool(op, "checked", what)?,
            selected: get_bool(op, "selected", what)?,
            expanded: get_bool(op, "expanded", what)?,
            value: value_str,
            numeric,
            edit,
            scrollable: get_bool(op, "scroll", what)?.unwrap_or(role == "region"),
            offset: (0.0, 0.0),
            level: get_num(op, "level", what)?.map(|n| n as u32),
            // "polite" (said when the person pauses), "assertive" (said
            // at once), "off" (a status's or a log's own politeness taken
            // back); anything else is polite, as it always was
            live: get_str(op, "live", what)?.map(str::to_string),
            content: get_pair(op, "content", what)?,
            modal: get_bool(op, "modal", what)?.unwrap_or(false),
            grab: get_bool(op, "grab", what)?.unwrap_or(false),
            decorative: get_bool(op, "decorative", what)?.unwrap_or(false),
            inert: get_bool(op, "inert", what)?.unwrap_or(false),
            drags_window: match get_str(op, "drag", what)? {
                None => false,
                Some("window") => true,
                Some(other) => {
                    return Err(format!("{what}: \"drag\" is \"window\", got \"{other}\""));
                }
            },
            actions: match get(op, "actions") {
                None | Some(Value::Unit) => Vec::new(),
                Some(Value::List(l)) => l
                    .iter()
                    .map(|v| match v {
                        Value::String(t) => Ok(t.to_string()),
                        other => Err(format!(
                            "{what}: \"actions\" must be a list of labels, got {other}"
                        )),
                    })
                    .collect::<Res<Vec<_>>>()?,
                Some(other) => {
                    return Err(format!(
                        "{what}: \"actions\" must be a list of labels, got {other}"
                    ));
                }
            },
            draw: get(op, "draw").cloned(),
            wheel: get_bool(op, "wheel", what)?.unwrap_or(false),
            wheel_x: get_bool(op, "wheel_x", what)?.unwrap_or(false),
            active: get_str(op, "active", what)?.map(str::to_string),
            image: get(op, "image").cloned(),
            fit: get_str(op, "fit", what)?.unwrap_or("contain").to_string(),
            input: get_bool(op, "input", what)?.unwrap_or(false),
            ime_area: super::values::get_rect(op, "ime_area", what)?,
            // (index, count); one that cannot be (an index past the
            // count) is left out rather than refuse the patch
            pos: get(op, "pos")
                .and_then(nums)
                .and_then(|v| match v.as_slice() {
                    [i, n] if *i >= 0.0 && *n >= 1.0 && i < n => {
                        Some((*i as u32, n.min(u32::MAX as f32) as u32))
                    }
                    _ => None,
                }),
        };
        Ok(node)
    }

    fn upsert(&mut self, op: NodeOp, what: &str, out: &mut Applied) -> Res<()> {
        let NodeOp {
            key,
            parent,
            node,
            index,
        } = op;
        if let Some(p) = &parent {
            if !self.nodes.contains_key(p) {
                return Err(format!(
                    "{what}: node \"{key}\" names parent \"{p}\", which does not exist (send a parent before its children)"
                ));
            }
            if *p == key || self.is_ancestor(&key, p) {
                return Err(format!("{what}: node \"{key}\" cannot be its own ancestor"));
            }
        }
        let mut node = node?;
        if node.edit.is_some() {
            out.edits.push(key.clone());
        }
        let previous = self.nodes.get(&key);
        if let Some(prev) = previous {
            node.children = prev.children.clone();
            node.offset = prev.offset;
        }
        let old_parent = previous.and_then(|n| n.parent.clone());
        let was_root = self.root.as_deref() == Some(key.as_str());
        // Detach from the old parent (or the root slot) when it moved.
        if previous.is_some() && old_parent != parent {
            match &old_parent {
                Some(op) => {
                    if let Some(p) = self.nodes.get_mut(op) {
                        p.children.retain(|c| *c != key);
                    }
                }
                None => {
                    if was_root {
                        self.root = None;
                    }
                }
            }
        }
        match &parent {
            None => {
                if let Some(r) = &self.root
                    && *r != key
                {
                    return Err(format!(
                        "{what}: node \"{key}\" has no parent, but \"{r}\" is already the window's root"
                    ));
                }
                self.root = Some(key.clone());
            }
            Some(p) => {
                let index = index?;
                let parent_node = self.nodes.get_mut(p).expect("checked above");
                let at = parent_node.children.iter().position(|c| *c == key);
                match (at, index) {
                    (Some(i), Some(want)) if i != want => {
                        parent_node.children.remove(i);
                        let want = want.min(parent_node.children.len());
                        parent_node.children.insert(want, key.clone());
                    }
                    (Some(_), _) => {}
                    (None, Some(want)) => {
                        let want = want.min(parent_node.children.len());
                        parent_node.children.insert(want, key.clone());
                    }
                    (None, None) => parent_node.children.push(key.clone()),
                }
            }
        }
        self.nodes.insert(key.clone(), node);
        self.clamp_scroll(&key);
        Ok(())
    }

    pub fn is_ancestor(&self, maybe: &str, of: &str) -> bool {
        let mut at = self.nodes.get(of).and_then(|n| n.parent.clone());
        while let Some(k) = at {
            if k == maybe {
                return true;
            }
            at = self.nodes.get(&k).and_then(|n| n.parent.clone());
        }
        false
    }

    pub fn remove(&mut self, key: &str, out: &mut Applied) {
        let Some(node) = self.nodes.remove(key) else {
            return;
        };
        match &node.parent {
            Some(p) => {
                if let Some(pn) = self.nodes.get_mut(p) {
                    pn.children.retain(|c| c != key);
                }
            }
            None => {
                if self.root.as_deref() == Some(key) {
                    self.root = None;
                }
            }
        }
        out.removed.push(key.to_string());
        for slot in [&mut self.focus, &mut self.hover, &mut self.pressed] {
            if slot.as_deref() == Some(key) {
                *slot = None;
            }
        }
        for child in node.children {
            // The children's parent is gone; detach them first so the
            // recursion does not look for it.
            if let Some(c) = self.nodes.get_mut(&child) {
                c.parent = None;
            }
            self.remove_orphan(&child, out);
        }
    }

    fn remove_orphan(&mut self, key: &str, out: &mut Applied) {
        let Some(node) = self.nodes.remove(key) else {
            return;
        };
        out.removed.push(key.to_string());
        for slot in [&mut self.focus, &mut self.hover, &mut self.pressed] {
            if slot.as_deref() == Some(key) {
                *slot = None;
            }
        }
        for child in node.children {
            self.remove_orphan(&child, out);
        }
    }

    /// The node's style in its current state.
    pub fn effective_style(&self, node: &Node) -> Style {
        let mut st = node.style.clone();
        let k = Some(node.key.as_str());
        let hovered = self.hover.as_deref() == k
            || (node.style.group_hover
                && self
                    .hover
                    .as_deref()
                    .is_some_and(|h| self.is_ancestor(h, &node.key)));
        let states = [
            hovered && !node.disabled,
            self.pressed.as_deref() == k && !node.disabled,
            self.focus.as_deref() == k && (self.focus_visible || node.edit.is_some()),
        ];
        for (i, on) in states.iter().enumerate() {
            if *on && let Some(v) = &node.variants[i] {
                let _ = st.apply(v, "variant");
            }
        }
        st.continuous = st.corner.unwrap_or(self.continuous);
        st
    }

    /// The node's rectangle in window coordinates (logical pixels).
    pub fn absolute(&self, key: &str) -> Option<[f32; 4]> {
        let node = self.nodes.get(key)?;
        let mut x = node.rect[0];
        let mut y = node.rect[1];
        let mut at = node.parent.clone();
        while let Some(p) = at {
            let pn = self.nodes.get(&p)?;
            x += pn.rect[0] - pn.offset.0;
            y += pn.rect[1] - pn.offset.1;
            at = pn.parent.clone();
        }
        Some([x, y, node.rect[2], node.rect[3]])
    }

    /// What of a node shows: its absolute box cut by every ancestor
    /// that scrolls or clips, `None` when nothing of it does.
    pub fn visible(&self, key: &str) -> Option<[f32; 4]> {
        let a = self.absolute(key)?;
        let (mut x0, mut y0, mut x1, mut y1) = (a[0], a[1], a[0] + a[2], a[1] + a[3]);
        let mut at = self.nodes.get(key)?.parent.clone();
        while let Some(p) = at {
            let pn = self.nodes.get(&p)?;
            if pn.scrollable || pn.style.clip {
                let b = self.absolute(&p)?;
                x0 = x0.max(b[0]);
                y0 = y0.max(b[1]);
                x1 = x1.min(b[0] + b[2]);
                y1 = y1.min(b[1] + b[3]);
            }
            at = pn.parent.clone();
        }
        (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
    }

    /// The extent of a node's children, for clamping its scroll.
    pub fn content_size(&self, node: &Node) -> (f32, f32) {
        let (mut w, mut h) = node.content.unwrap_or((0.0, 0.0));
        for c in &node.children {
            if let Some(cn) = self.nodes.get(c) {
                w = w.max(cn.rect[0] + cn.rect[2]);
                h = h.max(cn.rect[1] + cn.rect[3]);
            }
        }
        (w, h)
    }

    pub fn clamp_scroll(&mut self, key: &str) {
        let Some(node) = self.nodes.get(key) else {
            return;
        };
        let (cw, ch) = self.content_size(node);
        let max_x = (cw - node.rect[2]).max(0.0);
        let max_y = (ch - node.rect[3]).max(0.0);
        let n = self.nodes.get_mut(key).expect("present");
        n.offset.0 = n.offset.0.clamp(0.0, max_x);
        n.offset.1 = n.offset.1.clamp(0.0, max_y);
    }

    /// The topmost node under a point (logical window coordinates),
    /// honouring clipping and scrolling. Later siblings are on top.
    pub fn hit(&self, x: f32, y: f32) -> Option<String> {
        // Under a modal layer, only the layer answers.
        if let Some(m) = self.modal_root() {
            let n = self.nodes.get(&m)?;
            let abs = self.absolute(&m)?;
            return self.hit_in(&m, abs[0] - n.rect[0], abs[1] - n.rect[1], x, y);
        }
        let root = self.root.as_ref()?;
        self.hit_in(root, 0.0, 0.0, x, y)
    }

    /// Whether a press at a point moves the window: the node under it is
    /// in a `drag: "window"` node, with nothing that takes a press (a
    /// control, a field, a canvas that hears the pointer) between them.
    pub fn drags_window_at(&self, x: f32, y: f32) -> bool {
        let Some(mut at) = self.hit(x, y) else {
            return false;
        };
        loop {
            let Some(n) = self.nodes.get(&at) else {
                return false;
            };
            if n.drags_window {
                return true;
            }
            if n.focusable
                || n.edit.is_some()
                || n.wheel
                || n.draw.is_some()
                || n.scrollable
                || n.modal
            {
                return false;
            }
            match &n.parent {
                Some(p) => at = p.clone(),
                None => return false,
            }
        }
    }

    /// The topmost modal layer: the last modal node in tree order.
    pub fn modal_root(&self) -> Option<String> {
        fn walk(s: &Scene, key: &str, found: &mut Option<String>) {
            let Some(n) = s.nodes.get(key) else {
                return;
            };
            if n.modal {
                *found = Some(key.to_string());
            }
            for c in &n.children {
                walk(s, c, found);
            }
        }
        let mut found = None;
        if let Some(r) = &self.root {
            walk(self, r, &mut found);
        }
        found
    }

    /// Whether `key` is `ancestor` or inside it.
    pub fn within(&self, key: &str, ancestor: &str) -> bool {
        let mut at = Some(key.to_string());
        while let Some(k) = at {
            if k == ancestor {
                return true;
            }
            at = self.nodes.get(&k).and_then(|n| n.parent.clone());
        }
        false
    }

    fn hit_in(&self, key: &str, ox: f32, oy: f32, x: f32, y: f32) -> Option<String> {
        let node = self.nodes.get(key)?;
        // an inert node is never under the pointer itself; a child of it
        // that is not inert may be (a grip laid over a field's edge)
        if node.inert && node.children.is_empty() {
            return None;
        }
        // hidden (`visible: false`, maybe until hovered): nothing in it is
        // under the pointer
        if !self.shown(node) {
            return None;
        }
        let rx = ox + node.rect[0];
        let ry = oy + node.rect[1];
        let inside = x >= rx && y >= ry && x < rx + node.rect[2] && y < ry + node.rect[3];
        let clips = node.style.clip || node.scrollable;
        if clips && !inside {
            return None;
        }
        let cx = rx - node.offset.0;
        let cy = ry - node.offset.1;
        // Children that grab the pointer first, then the rest, each topmost
        // (last) first.
        let grabs = |c: &&String| self.nodes.get(c.as_str()).is_some_and(|n| n.grab);
        let order = node
            .children
            .iter()
            .rev()
            .filter(grabs)
            .chain(node.children.iter().rev().filter(|c| !grabs(c)));
        for child in order {
            if let Some(h) = self.hit_in(child, cx, cy, x, y) {
                return Some(h);
            }
        }
        if node.inert {
            None
        } else if inside && node.role != "text" || inside && node.parent.is_none() {
            Some(key.to_string())
        } else {
            None
        }
    }

    /// Whether the node is visible in its current state (`visible`, which
    /// a variant may change). Its state is looked at only when its style or
    /// one of its variants says `visible`.
    pub fn shown(&self, node: &Node) -> bool {
        let says = node
            .variants
            .iter()
            .flatten()
            .any(|v| get(v, "visible").is_some());
        if !says {
            return node.style.visible;
        }
        self.effective_style(node).visible
    }

    /// The nearest node at or above `key` whose role activates, or that
    /// takes focus — what a click on `key` is a click on.
    pub fn target_up(&self, key: &str, pred: impl Fn(&Node) -> bool) -> Option<String> {
        let mut at = Some(key.to_string());
        while let Some(k) = at {
            let n = self.nodes.get(&k)?;
            if pred(n) {
                return Some(k);
            }
            at = n.parent.clone();
        }
        None
    }

    /// The nearest scrollable node at or above `key`.
    pub fn scroller_up(&self, key: &str) -> Option<String> {
        self.target_up(key, |n| n.scrollable)
    }

    /// Focusable nodes in tree order, skipping disabled ones.
    pub fn focus_order(&self) -> Vec<String> {
        let mut out = Vec::new();
        // A modal layer traps the focus.
        let start = self.modal_root().or_else(|| self.root.clone());
        if let Some(r) = &start {
            self.collect_focusable(r, &mut out);
        }
        out
    }

    fn collect_focusable(&self, key: &str, out: &mut Vec<String>) {
        let Some(n) = self.nodes.get(key) else {
            return;
        };
        // A node laid out with no area (a row squeezed to nothing) cannot
        // be shown, scrolled to or clicked: Tab passes it, and what it
        // clips with it.
        let empty = n.rect[2] <= 0.0 || n.rect[3] <= 0.0;
        if n.focusable && !n.disabled && !empty {
            out.push(key.to_string());
        }
        if empty && n.style.clip && !n.scrollable {
            return;
        }
        for c in &n.children {
            self.collect_focusable(c, out);
        }
    }

    /// Scroll every scrollable ancestor so `key` is visible, across and
    /// down: the scrollers that moved, with their offsets (each says so
    /// with `scrolled`).
    pub fn reveal(&mut self, key: &str) -> Vec<(String, (f32, f32))> {
        let mut moved = Vec::new();
        let Some(mut at) = self.nodes.get(key).and_then(|n| n.parent.clone()) else {
            return moved;
        };
        loop {
            let (Some(target), Some(sc)) = (self.absolute(key), self.absolute(&at)) else {
                return moved;
            };
            let parent_next = self.nodes.get(&at).and_then(|n| n.parent.clone());
            if self.nodes.get(&at).is_some_and(|n| n.scrollable) {
                let before = self.nodes[&at].offset;
                let n = self.nodes.get_mut(&at).expect("present");
                if target[1] < sc[1] {
                    n.offset.1 -= sc[1] - target[1];
                } else if target[1] + target[3] > sc[1] + sc[3] {
                    n.offset.1 += target[1] + target[3] - (sc[1] + sc[3]);
                }
                if target[0] < sc[0] {
                    n.offset.0 -= sc[0] - target[0];
                } else if target[0] + target[2] > sc[0] + sc[2] {
                    n.offset.0 += target[0] + target[2] - (sc[0] + sc[2]);
                }
                self.clamp_scroll(&at);
                let after = self.nodes[&at].offset;
                if after != before {
                    moved.push((at.clone(), after));
                }
            }
            match parent_next {
                Some(p) => at = p,
                None => return moved,
            }
        }
    }

    /// A node as a map, for `gui.read`.
    pub fn node_value(&self, key: &str) -> Option<Value> {
        let n = self.nodes.get(key)?;
        let abs = self.absolute(key)?;
        Some(map(vec![
            ("key", s(&n.key)),
            ("role", s(&n.role)),
            (
                "bounds",
                Value::Tuple(Arc::new(abs.iter().map(|v| float(*v)).collect())),
            ),
            ("text", opt_str(n.text.as_deref())),
            ("name", opt_str(n.name.as_deref())),
            (
                "children",
                Value::List(Arc::new(n.children.iter().map(|c| s(c)).collect())),
            ),
            (
                "offset",
                Value::Tuple(Arc::new(vec![float(n.offset.0), float(n.offset.1)])),
            ),
        ]))
    }
}

// ── device-pixel snapping ───────────────────────────────────────────
/// A span `[a, a + len)` in device pixels on whole pixels: a thin one
/// (under three pixels: a hairline, a rule) keeps its thickness rounded
/// (half a pixel down, never under one) and moves to the nearest pixel, so
/// every hairline at a fractional scale is the same crisp line; a wider one
/// has each edge on its nearest pixel line (edges two boxes share stay
/// shared).
pub fn snap_span(a: f32, len: f32) -> (f32, f32) {
    if !a.is_finite() || !len.is_finite() || len <= 0.0 {
        return (a, len);
    }
    if len < 3.0 {
        let t = round_down_half(len).max(1.0);
        // centred where the thin span was
        let mid = a + len / 2.0;
        let a0 = (mid - t / 2.0).round();
        return (a0, t);
    }
    let a0 = a.round();
    let a1 = (a + len).round();
    (a0, (a1 - a0).max(1.0))
}

/// `v` rounded to a whole number, a half going down (1.5 → 1).
pub fn round_down_half(v: f32) -> f32 {
    (v - 0.5).ceil()
}

/// A box in device pixels on whole pixels ([`snap_span`] across and down).
pub fn snap_box(x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (x, w) = snap_span(x, w);
    let (y, h) = snap_span(y, h);
    (x, y, w, h)
}

/// A border's width in device pixels on whole pixels: a half rounds down,
/// and a border is never thinner than a pixel.
pub fn snap_width(bw: f32) -> f32 {
    if bw <= 0.0 {
        0.0
    } else {
        round_down_half(bw).max(1.0)
    }
}
