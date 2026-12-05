//! The shelf on screen, as the Studio designs it (`ui/apps/studio/src/pages/transfer.rs`):
//! Waiting (a dashed outline: drop here), Dropping (the accent outline, a little larger),
//! Holding (the newest three fanned, a count in the corner) and Receiving (the pile dimmed, a
//! progress line under it). Built from studio-ui's tokens; the drop zone, pile, count badge and
//! progress line are local until the library has them.

use rune::{Color, Cx, El, Image, SurfaceFit, col, el, text};
use studio_ui::color::Colors;
use studio_ui::{icons, motion, radius, space};

use crate::controller::Shelf;
use crate::model::ShelfItem;
use crate::placement::SIDE as SIDE_F64;
use crate::thumbs::{self, Kind};

/// The shelf's side, 116 points square.
const SIDE: f32 = SIDE_F64 as f32;

/// What the shelf is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Waiting,
    Dropping,
    Holding,
    Receiving,
}

pub fn look(s: &Shelf) -> Look {
    if s.targeted {
        Look::Dropping
    } else if s.store.is_empty() {
        Look::Waiting
    } else if s.store.items().any(ShelfItem::is_pending) {
        Look::Receiving
    } else {
        Look::Holding
    }
}

pub fn view(s: &Shelf, cx: &mut Cx<Shelf>) -> El {
    let c = Colors::new(cx.system_dark());
    let shelf = shelf(s, &c, cx.env().scale);
    if s.desk { desk(&c, shelf) } else { shelf }
}

fn shelf(s: &Shelf, c: &Colors, scale: f32) -> El {
    let count = s.store.item_count();
    let base = el()
        .key("shelf")
        .size(SIDE, SIDE)
        .radius(radius::xl())
        .center()
        .fill(c.surface)
        .motion(motion::CONTROL)
        .role("group")
        .label(match count {
            0 => "Transfer: drop files here".to_owned(),
            1 => "Transfer: 1 item".to_owned(),
            n => format!("Transfer: {n} items"),
        })
        .on_drop_files(|s: &mut Shelf, files, _| s.drop_files(files))
        .on_drop_text(|s: &mut Shelf, text, _| s.drop_text(text))
        .on_drop_hover(|s: &mut Shelf, over, _| s.targeted = over)
        .on_secondary_press(|s: &mut Shelf, at, tx| s.context_menu(at, tx));
    match look(s) {
        Look::Waiting => base.child(drop_zone(c, false)),
        Look::Dropping => base.scale(1.04).child(drop_zone(c, true)),
        Look::Holding => {
            let shelf = base.border(1.0, c.border).child(pile(s, c, scale, 1.0));
            if count > 1 { shelf.child(count_badge(c, count)) } else { shelf }
        }
        Look::Receiving => {
            // Of the drops still arriving, how much is in.
            let arriving: Vec<&ShelfItem> = s.store.stacks.iter().filter(|st| st.items.iter().any(ShelfItem::is_pending)).flat_map(|st| st.items.iter()).collect();
            let ready = arriving.iter().filter(|i| !i.is_pending()).count();
            base.border(1.0, c.border).child(pile(s, c, scale, 0.45)).child(progress_line(c, ready as f32 / arriving.len().max(1) as f32))
        }
    }
}

/// Where to drop: a dashed outline while waiting, the accent once something is over it.
fn drop_zone(c: &Colors, hot: bool) -> El {
    let ink = if hot { c.caret } else { c.text_muted };
    let zone = el().key("zone").size(SIDE - 16.0, SIDE - 16.0).radius(radius::lg()).center();
    let zone = if hot { zone.fill(c.caret.alpha(0.12)).border(1.0, c.caret) } else { zone.border(1.0, c.text.alpha(0.22)).border_dash(4.0, 4.0) };
    let label = if hot { text("Drop").font(studio_ui::text::small_strong()) } else { text("Drop here").font(studio_ui::text::small()) };
    zone.child(col().gap(space::s1()).center().child(icons::balanced(&icons::DOWNLOAD, icons::SIZE, ink)).child(label.color(ink)))
}

/// The newest three items, fanned: the newest on top. Dragging it takes everything.
fn pile(s: &Shelf, c: &Colors, scale: f32, opacity: f32) -> El {
    let mut p = el().key("pile").size(SIDE, SIDE).absolute(0.0, 0.0);
    let newest: Vec<&ShelfItem> = s.store.items().take(3).collect();
    for (i, item) in newest.iter().enumerate().rev() {
        p = p.child(card(c, item, s.thumbs.image(item, scale), i));
    }
    p.opacity(opacity)
        .drag_out(|s: &Shelf| s.drag_item())
        .on_drag_start(|s: &mut Shelf, _| s.drag_out_started())
        .on_drag_end(|s: &mut Shelf, outcome, _| s.drag_out_ended(outcome))
}

/// One item in the pile: a picture as a print with a white edge, anything else as its icon.
/// Each sits a step further back: 6 points left, 2 up and 7° turned.
fn card(c: &Colors, item: &ShelfItem, image: Option<Image>, i: usize) -> El {
    let step = i as f32;
    let (cx, cy) = (58.0 - step * 6.0, 55.0 - step * 2.0);
    let turn = -(step * 7.0_f32).to_radians();
    let ready = image.filter(|img| img.size().is_some());
    let key = format!("card-{}", item.id);
    match thumbs::kind(item) {
        Kind::Picture => {
            let (w, h) = ready.as_ref().and_then(Image::size).map_or((60.0, 42.0), |[w, h]| fit(w as f32, h as f32, 60.0));
            let photo = el().size(w - 3.0, h - 3.0).radius(radius::sm() - 1.5).clip_rounded(radius::sm() - 1.5).fill(c.text.alpha(0.08));
            let photo = match &ready {
                Some(img) => photo.pixels_fit(img.pixels(), SurfaceFit::Fill),
                None => photo,
            };
            el().key(key)
                .size(w, h)
                .padding(1.5)
                .radius(radius::sm())
                .fill(Color::WHITE.alpha(0.9))
                .shadow(1.0, 3.0, c.shadow)
                .child(photo)
                .absolute(cx - w / 2.0, cy - h / 2.0)
                .rotate(turn)
        }
        Kind::Icon => {
            let icon = el().key(key).size(56.0, 56.0).absolute(cx - 28.0, cy - 28.0).rotate(turn);
            match &ready {
                Some(img) => icon.pixels_fit(img.pixels(), SurfaceFit::Fit),
                None => icon,
            }
        }
    }
}

/// `w`×`h` scaled to fit a `side` square.
fn fit(w: f32, h: f32, side: f32) -> (f32, f32) {
    if w <= 0.0 || h <= 0.0 {
        return (side, side);
    }
    let k = side / w.max(h);
    ((w * k).round().max(12.0), (h * k).round().max(12.0))
}

/// How many items the shelf holds, in its bottom-right corner.
fn count_badge(c: &Colors, n: usize) -> El {
    let label = n.to_string();
    // Mono digits are 0.6 em; keep the right edge 8 points in as the count grows.
    let w = (label.len() as f32 * 7.2 + 2.0 * space::s1_5()).max(22.0);
    el().key("count")
        .absolute(SIDE - 8.0 - w, SIDE - 26.0)
        .h(18.0)
        .min_w(22.0)
        .px(space::s1_5())
        .radius(radius::sm())
        .fill(c.background)
        .border(1.0, c.border)
        .center()
        .child(text(label).font(studio_ui::text::mono()).color(c.text))
}

/// How much of what's arriving is in, as a line under the pile.
fn progress_line(c: &Colors, done: f32) -> El {
    let track = SIDE - 28.0;
    // Something always shows, so a single arriving file still reads as under way.
    let filled = track * done.clamp(0.0, 1.0).max(0.12);
    el().key("progress")
        .absolute(14.0, SIDE - 18.0)
        .size(track, 3.0)
        .radius(1.5)
        .fill(c.text.alpha(0.12))
        .child(el().key("progress-bar").size(filled, 3.0).radius(1.5).fill(c.caret))
}

/// The shelf as it shows on screen, for headless renders: the window's rounded corners and
/// shadow (AppKit draws both around the real window) on the desk around it.
fn desk(c: &Colors, shelf: El) -> El {
    let pad = space::s6();
    el().key("desk").size(SIDE + 2.0 * pad, SIDE + 2.0 * pad).fill(c.background).center().child(
        el().key("window")
            .size(SIDE, SIDE)
            .radius(radius::xl())
            .fill(c.surface)
            .shadow(8.0, 24.0, c.shadow)
            .child(el().size(SIDE, SIDE).radius(radius::xl()).clip_rounded(radius::xl()).child(shelf)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fit_the_pile() {
        assert_eq!(fit(600.0, 400.0, 60.0), (60.0, 40.0));
        assert_eq!(fit(400.0, 600.0, 60.0), (40.0, 60.0));
        assert_eq!(fit(6000.0, 10.0, 60.0), (60.0, 12.0));
    }
}
