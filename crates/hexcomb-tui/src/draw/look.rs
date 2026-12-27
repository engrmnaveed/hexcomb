//! The colours, and the small helpers that every window is drawn with.
use super::*;

pub(super) const fn c(v: u32) -> Color {
    Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
pub(super) const BACK: Color = c(0x101114);
pub(super) const PANEL: Color = c(0x18191d);
pub(super) const POPUP: Color = c(0x26282e);
pub(super) const EDGE: Color = c(0x2e3138);
pub(super) const RAISED: Color = c(0x474b55);
pub(super) const FAINT: Color = c(0x4b4f58);
pub(super) const TEXT: Color = c(0xced2da);
pub(super) const DIM: Color = c(0x7d828d);
pub(super) const WHITE: Color = c(0xffffff);
pub(super) const BLUE: Color = c(0x5b9bf8);
pub(super) const SELECT: Color = c(0x27447a);
pub(super) const REST: Color = c(0x2a2d34);
pub(super) const MINE: Color = c(0x1b2136);
pub(super) const HONEY: Color = c(0xf5b83d);
pub(super) const GREEN: Color = c(0x6cb47a);
pub(super) const RED: Color = c(0xe0696b);
pub(super) const RUST: Color = c(0xc98a55);
pub(super) const ADDED: Color = c(0x1f3a29);
pub(super) const REMOVED: Color = c(0x44272b);
pub(super) const CHANGED: Color = c(0x222f49);
pub(super) const EMPTY: Color = c(0x1d1e22);
pub(super) const DONE: Color = c(0x1b2420);
pub(super) const CLASH: Color = c(0x3d2629);
pub(super) const LANES: [Color; 8] =
    [c(0x7fae3f), c(0x8a7bea), c(0x35a78a), c(0xc45fc0), c(0xd49a3a), c(0x4a9fe0), c(0xd96a6a), c(0x5fb8c4)];

pub(super) fn s(f: Color) -> Style {
    Style::new().fg(f)
}
pub(super) fn bold(f: Color) -> Style {
    s(f).add_modifier(Modifier::BOLD)
}
pub(super) fn cut(t: &str, w: usize) -> String {
    if width(t) <= w {
        return t.into();
    }
    let (mut o, mut n) = (String::new(), 0);
    for g in t.graphemes(true) {
        let k = width(g);
        if n + k + 1 > w {
            break;
        }
        o.push_str(g);
        n += k
    }
    if w > 0 {
        o.push('…')
    }
    o
}
/// The same place, for the app, which knows nothing about this library.
pub(super) fn area(r: R) -> hexcomb_app::Rect {
    hexcomb_app::Rect { x: r.x, y: r.y, w: r.width, h: r.height }
}
pub(super) fn fit(t: &str, w: usize) -> String {
    let t = cut(t, w);
    let n = width(&t);
    format!("{t}{}", " ".repeat(w.saturating_sub(n)))
}
pub(super) fn put(b: &mut Buffer, x: u16, y: u16, w: u16, l: impl Into<Line<'static>>) {
    if b.area.contains((x, y).into()) {
        b.set_line(x, y, &l.into(), w.min(b.area.right() - x));
    }
}
pub(super) fn right(b: &mut Buffer, r: R, y: u16, l: Line<'static>) {
    let w = (l.width() as u16).min(r.width);
    put(b, r.right().saturating_sub(w), y, w, l)
}
pub(super) fn state(k: Kind) -> Color {
    match k {
        Kind::Added => GREEN,
        Kind::New => RED,
        Kind::Deleted => DIM,
        Kind::Conflict => RED,
        _ => BLUE,
    }
}
pub(super) fn letter(k: Kind) -> &'static str {
    match k {
        Kind::Added => "A",
        Kind::New => "N",
        Kind::Deleted => "D",
        Kind::Conflict => "!",
        Kind::Renamed => "R",
        Kind::Changed => "M",
    }
}
pub(super) fn class(k: Class) -> Style {
    match k {
        Class::Plain => s(TEXT),
        Class::Keyword => s(c(0xd08a5b)),
        Class::Text => s(c(0x7fb07a)),
        Class::Comment => s(DIM),
        Class::Number => s(c(0x4fb3c0)),
        Class::Heading => bold(c(0xc98be0)),
        Class::Function => s(c(0x6da8f5)),
        Class::Type => s(c(0x5fb8a8)),
        Class::Constant => s(c(0xc792d8)),
        Class::Property => s(c(0xc792b8)),
        Class::Tag => s(c(0xd9b56a)),
        Class::Attribute => s(c(0xb8b06a)),
        Class::Link => s(BLUE).add_modifier(Modifier::UNDERLINED),
        Class::Punctuation => s(c(0xa9aeb8)),
    }
}

/// A stand-in for a symbol that the fonts of the classic Windows console don't have.
pub fn plainer(symbol: &str) -> Option<&'static str> {
    Some(match symbol {
        "☰" | "▤" => "≡",
        "◎" | "◇" => "◊",
        "◆" => "♦",
        "◉" => "○",
        "⎇" => "├",
        "✓" => "√",
        "✗" => "x",
        "↻" => "»",
        "✎" => "¶",
        "⌕" => "»",
        "⟳" => "~",
        "⏎" => "¶",
        "⋯" => "…",
        "↗" => "↑",
        "↙" => "↓",
        "▎" => "▌",
        _ => return None,
    })
}

/// The nearest colour in the 256-colour palette, for terminals that don't show full colour.
pub fn simpler(c: Color) -> Color {
    let Color::Rgb(r, g, b) = c else { return c };
    let steps = [0u8, 95, 135, 175, 215, 255];
    let near = |v: u8| (0..6).min_by_key(|i| steps[*i].abs_diff(v)).unwrap();
    let far = |x: [u8; 3]| [r, g, b].iter().zip(x).map(|(a, b)| (a.abs_diff(b) as u32).pow(2)).sum::<u32>();
    let (x, y, z) = (near(r), near(g), near(b));
    let grey = ((r as u32 + g as u32 + b as u32) / 3).saturating_sub(3) / 10;
    let grey = grey.min(23) as u8;
    let v = 8 + grey * 10;
    if far([v, v, v]) < far([steps[x], steps[y], steps[z]]) {
        Color::Indexed(232 + grey)
    } else {
        Color::Indexed((16 + 36 * x + 6 * y + z) as u8)
    }
}
