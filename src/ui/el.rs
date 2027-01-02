//! What a page is made of: boxes, texts, icons and drawings. A page is written
//! down anew whenever something changes, and `layout.rs` puts it in its place.

use super::colour::{Colour, Slate};
use super::edit::Edit;
use super::gfx::Gfx;
use super::shape::{Point, Rect};
use super::text::{Font, Letters, Marks, Side, Wrap};
use super::{Key, Mods, Pointer};
use crate::page::Page;
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// Tells one thing from all others, also after the page was written anew.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Id(u64);

pub fn id(of: impl Hash) -> Id {
    let mut hash = DefaultHasher::new();
    of.hash(&mut hash);
    Id(hash.finish())
}

pub type Act = Rc<dyn Fn(&mut Page)>;
pub type KeyAct = Rc<dyn Fn(&mut Page, Key, Mods) -> bool>;
pub type PokeAct = Rc<dyn Fn(&mut Page, Poke, Point)>;
pub type MenuAct = Rc<dyn Fn(&mut Page, Point)>;
/// Where something is dragged to, and whether it was let go there.
pub type PullAct = Rc<dyn Fn(&mut Page, Point, bool)>;

/// What the pointer does on a drawing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Poke {
    Over,
    Out,
    Press,
    Twice,
    Menu,
}

/// How a drawing is seen: when, and which part of the window can show it.
#[derive(Clone, Copy)]
pub struct Now {
    pub ms: f64,
    /// Nothing should move.
    pub calm: bool,
    pub seen: Rect,
}

/// Something that draws itself, such as a stack.
pub trait Canvas {
    /// Says whether it is still moving.
    fn draw(&mut self, g: &mut Gfx, letters: &mut Letters, r: Rect, now: Now, c: &Slate) -> bool;
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Flow {
    Down,
    Across,
    /// On top of each other.
    Layers,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Start,
    Middle,
    End,
    /// As large as there is room.
    Fill,
    /// The same, but in the middle if it can't be that wide.
    Centre,
    /// As far apart as there is room.
    Apart,
}

/// A column of a grid.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Track {
    Px(f32),
    /// A share of what is left.
    Share(f32),
    /// As wide as its widest part.
    Fit,
    /// As many as fit that are at least this wide, sharing what is left.
    Many(f32),
}

pub struct Style {
    pub flow: Flow,
    pub grid: Vec<Track>,
    /// How many columns of a grid it takes. 0 is all of them.
    pub spans: usize,
    pub wraps: bool,
    /// Between rows and between columns.
    pub gap: (f32, f32),
    /// Top, right, bottom, left.
    pub pad: [f32; 4],
    pub margin: [f32; 4],
    pub w: Option<f32>,
    pub h: Option<f32>,
    pub least: (f32, f32),
    pub most: (f32, f32),
    pub grows: f32,
    pub shrinks: bool,
    /// Where its parts go, across the way they flow and along it.
    pub across: Place,
    pub along: Place,
    /// Where it goes itself, if not where its neighbours do.
    pub own: Option<Place>,
    /// Out of the flow: how far from the top, right, bottom and left.
    pub pinned: Option<[Option<f32>; 4]>,
    pub clips: bool,
    pub scrolls: bool,
    /// Scrolls sideways to its end, without a bar.
    pub tail: bool,

    pub back: Colour,
    pub border: Option<Colour>,
    pub border_width: f32,
    pub lip: Option<Colour>,
    pub radius: f32,
    /// How far down, how soft, and the colour.
    pub shadows: Vec<(f32, f32, Colour)>,
    /// A strip along the left or the top.
    pub left_strip: Option<(f32, Colour)>,
    pub top_strip: Option<(f32, Colour)>,
    pub alpha: f32,
    /// Fades and is cut as one thing.
    pub whole: bool,
    /// Blurs what is under it, where the page is made of glass.
    pub frosts: bool,
    /// How far around it the line goes that shows where the keyboard is.
    pub ring: f32,
}

#[derive(Default)]
pub struct On {
    pub press: Option<Act>,
    /// As soon as the button goes down.
    pub down: Option<Act>,
    pub twice: Option<Act>,
    pub menu: Option<MenuAct>,
    pub keys: Option<KeyAct>,
    pub poke: Option<PokeAct>,
    pub over: Option<Rc<dyn Fn(&mut Page, bool)>>,
    /// It can be dragged, with the pointer looking like this.
    pub pull: Option<(PullAct, Pointer)>,
    /// The text in it has changed.
    pub change: Option<Act>,
}

pub struct Words {
    pub text: String,
    pub font: Font,
    pub colour: Colour,
    pub wrap: Wrap,
    pub side: Side,
    pub marks: Marks,
    pub mark: Colour,
    pub underlined: bool,
    /// How much of it has a line through it, from 0 to 1.
    pub struck: f32,
    pub selectable: bool,
}

pub struct Field {
    pub edit: Rc<RefCell<Edit>>,
    pub font: Font,
    pub hint: &'static str,
    pub colours: (Colour, Colour, Colour),
}

pub enum What {
    Box,
    Text(Words),
    Icon(&'static str, Colour, Option<Colour>),
    Canvas(Rc<RefCell<dyn Canvas>>),
    Drawn(Rc<dyn Fn(&mut Gfx, Rect)>),
    Field(Field),
}

pub struct El {
    pub id: Id,
    /// Whether it was given its name, or has one from where it is.
    pub named: bool,
    pub s: Style,
    pub what: What,
    pub kids: Vec<El>,
    pub on: On,
    pub tip: Option<String>,
    /// Turning the wheel over it scrolls this.
    pub rolls: Option<Id>,
    pub stops: bool,
    pub off: bool,
    /// Nothing below it can be reached.
    pub modal: bool,
    pub rect: Rect,
    /// What `layout.rs` worked out last: for which room, and the result.
    pub known: [Option<(u32, bool, (f32, f32))>; 2],
}

impl El {
    pub fn new(what: What) -> El {
        El {
            id: Id(0),
            named: false,
            s: Style {
                flow: Flow::Down,
                grid: vec![],
                spans: 1,
                wraps: false,
                gap: (0.0, 0.0),
                pad: [0.0; 4],
                margin: [0.0; 4],
                w: None,
                h: None,
                least: (0.0, 0.0),
                most: (f32::INFINITY, f32::INFINITY),
                grows: 0.0,
                shrinks: false,
                across: Place::Fill,
                along: Place::Start,
                own: None,
                pinned: None,
                clips: false,
                scrolls: false,
                tail: false,
                back: Colour::NONE,
                border: None,
                border_width: 1.0,
                lip: None,
                radius: 0.0,
                shadows: vec![],
                left_strip: None,
                top_strip: None,
                alpha: 1.0,
                whole: false,
                frosts: false,
                ring: 2.0,
            },
            what,
            kids: vec![],
            on: On::default(),
            tip: None,
            rolls: None,
            stops: false,
            off: false,
            modal: false,
            rect: Rect::default(),
            known: [None; 2],
        }
    }

    // ---- What it is called and what it is made of ---------------------------

    pub fn id(mut self, id: Id) -> El {
        (self.id, self.named) = (id, true);
        self
    }

    pub fn put(mut self, kids: impl Parts) -> El {
        kids.into(&mut self.kids);
        self
    }

    // ---- How large ----------------------------------------------------------

    pub fn pad(self, by: f32) -> El {
        self.pads(by, by, by, by)
    }

    pub fn pads(mut self, top: f32, right: f32, bottom: f32, left: f32) -> El {
        self.s.pad = [top, right, bottom, left];
        self
    }

    pub fn margins(mut self, top: f32, right: f32, bottom: f32, left: f32) -> El {
        self.s.margin = [top, right, bottom, left];
        self
    }

    pub fn above(mut self, by: f32) -> El {
        self.s.margin[0] = by;
        self
    }

    pub fn below(mut self, by: f32) -> El {
        self.s.margin[2] = by;
        self
    }

    pub fn gap(self, by: f32) -> El {
        self.gaps(by, by)
    }

    /// Between rows, and between columns.
    pub fn gaps(mut self, rows: f32, columns: f32) -> El {
        self.s.gap = (rows, columns);
        self
    }

    pub fn w(mut self, w: f32) -> El {
        self.s.w = Some(w);
        self
    }

    pub fn h(mut self, h: f32) -> El {
        self.s.h = Some(h);
        self
    }

    pub fn size(self, w: f32, h: f32) -> El {
        self.w(w).h(h)
    }

    pub fn least(mut self, w: f32, h: f32) -> El {
        self.s.least = (w, h);
        self
    }

    pub fn most(mut self, w: f32, h: f32) -> El {
        self.s.most = (w, h);
        self
    }

    pub fn grow(mut self) -> El {
        (self.s.grows, self.s.shrinks) = (1.0, true);
        self
    }

    /// Takes a larger or smaller share than its neighbours.
    pub fn grows(mut self, by: f32) -> El {
        (self.s.grows, self.s.shrinks) = (by, true);
        self
    }

    pub fn shrink(mut self) -> El {
        self.s.shrinks = true;
        self
    }

    // ---- Where --------------------------------------------------------------

    pub fn across(mut self, place: Place) -> El {
        self.s.across = place;
        self
    }

    pub fn along(mut self, place: Place) -> El {
        self.s.along = place;
        self
    }

    pub fn own(mut self, place: Place) -> El {
        self.s.own = Some(place);
        self
    }

    pub fn wraps(mut self) -> El {
        self.s.wraps = true;
        self
    }

    pub fn grid(mut self, tracks: impl Into<Vec<Track>>) -> El {
        self.s.grid = tracks.into();
        self
    }

    pub fn spans(mut self, columns: usize) -> El {
        self.s.spans = columns;
        self
    }

    pub fn pin(mut self, top: Option<f32>, right: Option<f32>, bottom: Option<f32>, left: Option<f32>) -> El {
        self.s.pinned = Some([top, right, bottom, left]);
        self
    }

    pub fn clips(mut self) -> El {
        self.s.clips = true;
        self
    }

    pub fn scrolls(mut self) -> El {
        (self.s.scrolls, self.s.clips, self.s.shrinks) = (true, true, true);
        self
    }

    pub fn tail(mut self) -> El {
        (self.s.tail, self.s.clips, self.s.shrinks) = (true, true, true);
        self
    }

    // ---- How it looks -------------------------------------------------------

    pub fn back(mut self, c: Colour) -> El {
        self.s.back = c;
        self
    }

    pub fn border(mut self, c: Colour) -> El {
        self.s.border = Some(c);
        self
    }

    pub fn border_width(mut self, width: f32) -> El {
        self.s.border_width = width;
        self
    }

    pub fn lip(mut self, c: Colour) -> El {
        self.s.lip = Some(c);
        self
    }

    pub fn radius(mut self, by: f32) -> El {
        self.s.radius = by;
        self
    }

    pub fn shadow(mut self, down: f32, blur: f32, c: Colour) -> El {
        self.s.shadows.push((down, blur, c));
        self
    }

    pub fn left_strip(mut self, width: f32, c: Colour) -> El {
        self.s.left_strip = Some((width, c));
        self
    }

    pub fn top_strip(mut self, height: f32, c: Colour) -> El {
        self.s.top_strip = Some((height, c));
        self
    }

    pub fn alpha(mut self, a: f32) -> El {
        self.s.alpha *= a;
        self
    }

    pub fn whole(mut self) -> El {
        self.s.whole = true;
        self
    }

    pub fn frosts(mut self) -> El {
        self.s.frosts = true;
        self
    }

    pub fn ring(mut self, by: f32) -> El {
        self.s.ring = by;
        self
    }

    /// Something in it shows where the keyboard is.
    pub fn unringed(self) -> El {
        self.ring(f32::NEG_INFINITY)
    }

    // ---- Text ---------------------------------------------------------------

    fn words(mut self, change: impl FnOnce(&mut Words)) -> El {
        if let What::Text(words) = &mut self.what {
            change(words);
        }
        self
    }

    pub fn ink(self, c: Colour) -> El {
        self.words(|w| w.colour = c)
    }

    pub fn weight(self, weight: u16) -> El {
        self.words(|w| w.font.weight = weight)
    }

    pub fn wrap(self, wrap: Wrap) -> El {
        self.words(|w| w.wrap = wrap)
    }

    /// On one line, and with … at the end if there is no room.
    pub fn cut(mut self) -> El {
        self.s.shrinks = true;
        self.words(|w| w.wrap = Wrap::Cut)
    }

    pub fn side(self, side: Side) -> El {
        self.words(|w| w.side = side)
    }

    pub fn right(self) -> El {
        self.side(Side::Right)
    }

    pub fn middle(self) -> El {
        self.side(Side::Middle)
    }

    pub fn underlined(self, on: bool) -> El {
        self.words(|w| w.underlined = on)
    }

    /// For one line: a line through so much of it, from 0 to 1.
    pub fn struck(self, part: f32) -> El {
        self.words(|w| w.struck = part)
    }

    pub fn marks(self, marks: Marks, c: Colour) -> El {
        self.words(|w| (w.marks, w.mark) = (marks, c))
    }

    /// Can be selected with the pointer, and copied.
    pub fn selectable(self) -> El {
        self.words(|w| w.selectable = true)
    }

    // ---- What it does -------------------------------------------------------

    pub fn press(mut self, act: impl Fn(&mut Page) + 'static) -> El {
        self.on.press = Some(Rc::new(act));
        self.stops = true;
        self
    }

    pub fn down(mut self, act: impl Fn(&mut Page) + 'static) -> El {
        self.on.down = Some(Rc::new(act));
        self
    }

    pub fn twice(mut self, act: impl Fn(&mut Page) + 'static) -> El {
        self.on.twice = Some(Rc::new(act));
        self
    }

    pub fn menu(mut self, act: impl Fn(&mut Page, Point) + 'static) -> El {
        self.on.menu = Some(Rc::new(act));
        self
    }

    pub fn keys(mut self, act: impl Fn(&mut Page, Key, Mods) -> bool + 'static) -> El {
        self.on.keys = Some(Rc::new(act));
        self
    }

    pub fn poke(mut self, act: impl Fn(&mut Page, Poke, Point) + 'static) -> El {
        self.on.poke = Some(Rc::new(act));
        self
    }

    pub fn over(mut self, act: impl Fn(&mut Page, bool) + 'static) -> El {
        self.on.over = Some(Rc::new(act));
        self
    }

    pub fn pull(mut self, pointer: Pointer, act: impl Fn(&mut Page, Point, bool) + 'static) -> El {
        self.on.pull = Some((Rc::new(act), pointer));
        self
    }

    pub fn change(mut self, act: impl Fn(&mut Page) + 'static) -> El {
        self.on.change = Some(Rc::new(act));
        self
    }

    pub fn tip(mut self, text: impl Into<String>) -> El {
        self.tip = Some(text.into());
        self
    }

    pub fn rolls(mut self, what: Id) -> El {
        self.rolls = Some(what);
        self
    }

    /// The keyboard can come here, or not.
    pub fn stops(mut self, on: bool) -> El {
        self.stops = on;
        self
    }

    pub fn off(mut self, off: bool) -> El {
        self.off = off;
        self
    }

    pub fn modal(mut self) -> El {
        self.modal = true;
        self
    }

    /// Does something to it only if.
    pub fn when(self, on: bool, change: impl FnOnce(El) -> El) -> El {
        if on { change(self) } else { self }
    }

    /// Whether the pointer means anything here.
    pub fn answers(&self) -> bool {
        self.on.press.is_some() || self.on.poke.is_some() || self.on.twice.is_some() || self.on.down.is_some() || self.on.pull.is_some() || matches!(self.what, What::Field(_))
    }

    /// The first part with this name, itself included.
    pub fn find(&self, id: Id) -> Option<&El> {
        if self.id == id { Some(self) } else { self.kids.iter().find_map(|k| k.find(id)) }
    }

    /// Gives everything that has no name one from its place, so that it is the
    /// same thing the next time.
    pub fn name(&mut self, up: Id, n: usize) {
        if !self.named {
            self.id = id((up, n));
        }
        for (n, kid) in self.kids.iter_mut().enumerate() {
            kid.name(self.id, n);
        }
    }
}

/// What can be put in a box: one thing, some or none.
pub trait Parts {
    fn into(self, all: &mut Vec<El>);
}

impl Parts for () {
    fn into(self, _: &mut Vec<El>) {}
}

impl Parts for El {
    fn into(self, all: &mut Vec<El>) {
        all.push(self);
    }
}

impl<P: Parts> Parts for Option<P> {
    fn into(self, all: &mut Vec<El>) {
        if let Some(part) = self {
            part.into(all);
        }
    }
}

impl<P: Parts> Parts for Vec<P> {
    fn into(self, all: &mut Vec<El>) {
        for part in self {
            part.into(all);
        }
    }
}

macro_rules! parts_of_tuples {
    ($($name:ident)+) => {
        impl<$($name: Parts),+> Parts for ($($name,)+) {
            #[allow(non_snake_case)]
            fn into(self, all: &mut Vec<El>) {
                let ($($name,)+) = self;
                $($name.into(all);)+
            }
        }
    };
}
parts_of_tuples!(A);
parts_of_tuples!(A B);
parts_of_tuples!(A B C);
parts_of_tuples!(A B C D);
parts_of_tuples!(A B C D E);
parts_of_tuples!(A B C D E F);
parts_of_tuples!(A B C D E F G);
parts_of_tuples!(A B C D E F G H);

/// Its parts go below each other.
pub fn col(kids: impl Parts) -> El {
    El::new(What::Box).put(kids)
}

/// Its parts go beside each other.
pub fn row(kids: impl Parts) -> El {
    let mut el = El::new(What::Box).put(kids);
    el.s.flow = Flow::Across;
    el
}

/// Its parts go on top of each other.
pub fn layers(kids: impl Parts) -> El {
    let mut el = El::new(What::Box).put(kids);
    el.s.flow = Flow::Layers;
    el
}

/// Takes the room that is left.
pub fn space() -> El {
    El::new(What::Box).grow()
}

/// Nothing, of a size.
pub fn blank(w: f32, h: f32) -> El {
    El::new(What::Box).size(w, h)
}

pub fn text(text: impl Into<String>, font: Font, colour: Colour) -> El {
    El::new(What::Text(Words {
        text: text.into(),
        font,
        colour,
        wrap: Wrap::Words,
        side: Side::Left,
        marks: vec![],
        mark: Colour::NONE,
        underlined: false,
        struck: 0.0,
        selectable: false,
    }))
}

pub fn icon(path: &'static str, size: f32, c: Colour) -> El {
    El::new(What::Icon(path, c, None)).size(size, size)
}

pub fn canvas(what: Rc<RefCell<dyn Canvas>>) -> El {
    El::new(What::Canvas(what))
}

pub fn drawn(w: f32, h: f32, how: impl Fn(&mut Gfx, Rect) + 'static) -> El {
    El::new(What::Drawn(Rc::new(how))).size(w, h)
}
