//! `Transfer --snapshot <dir>`: renders the shelf's states to PNGs, dark and light, for checking
//! the look without a screen recording. Each is a headless Rune render of one scene
//! (`Transfer --snap out.png --scene holding --theme dark`), drawn on a desk with the window's
//! corners and shadow, against a scratch shelf so the real one isn't touched.

use std::path::{Path, PathBuf};

use studio_ui::color::Oklch;

use crate::controller::Shelf;
use crate::model::{Paths, ShelfItem};
use crate::placement::SIDE;

/// Sets up one scene's shelf.
type Scene = fn(&mut Shelf);

/// The scenes `--scene` takes.
pub const SCENES: &[(&str, Scene)] = &[
    ("waiting", waiting),
    ("dropping", dropping),
    ("holding", holding),
    ("holding-files", holding_files),
    ("receiving", receiving),
];

fn on_desk(s: &mut Shelf) {
    s.desk = true;
    s.store.persist = false;
    s.store.stacks.clear();
}

fn waiting(s: &mut Shelf) {
    on_desk(s);
    s.drag_active = true;
}

fn dropping(s: &mut Shelf) {
    on_desk(s);
    s.drag_active = true;
    s.targeted = true;
}

/// Three photos, as the Studio draws them: blue on top, then yellow and green.
fn holding(s: &mut Shelf) {
    on_desk(s);
    let photos = photos(&s.store.paths);
    s.store.add(photos.iter().map(|p| ShelfItem::reference(p)).collect());
    s.thumbs.preload(&s.store, 2.0);
}

/// A document, a folder and a photo: files show their Finder icons.
fn holding_files(s: &mut Shelf) {
    on_desk(s);
    let dir = s.store.paths.support.join("samples");
    let _ = std::fs::create_dir_all(dir.join("Project"));
    let _ = std::fs::write(dir.join("Report.pdf"), b"%PDF-1.4\n");
    let photos = photos(&s.store.paths);
    s.store.add(vec![ShelfItem::reference(&dir.join("Report.pdf")), ShelfItem::reference(&dir.join("Project")), ShelfItem::reference(&photos[0])]);
    s.thumbs.preload(&s.store, 2.0);
}

/// One drop still arriving: three of its seven files are in.
fn receiving(s: &mut Shelf) {
    on_desk(s);
    let photos = photos(&s.store.paths);
    let mut items: Vec<ShelfItem> = photos.iter().map(|p| ShelfItem::reference(p)).collect();
    for n in 0..4 {
        items.push(ShelfItem::arriving(&s.store.paths.staging.join(format!("IMG_{}.jpg", 2050 + n))));
    }
    s.store.add(items);
    s.thumbs.preload(&s.store, 2.0);
}

/// Sample photos in the support folder's `samples`, drawn as the Studio's are.
fn photos(paths: &Paths) -> Vec<PathBuf> {
    let dir = paths.support.join("samples");
    let _ = std::fs::create_dir_all(&dir);
    [250.0_f32, 60.0, 150.0]
        .iter()
        .enumerate()
        .map(|(i, &hue)| {
            let path = dir.join(format!("IMG_{}.svg", 2041 + i));
            let _ = std::fs::write(&path, photo_svg(hue));
            path
        })
        .collect()
}

fn photo_svg(hue: f32) -> String {
    let hex = |c: Oklch| c.color().hex()[..7].to_owned();
    let (bg, dot) = (hex(Oklch::new(0.78, 0.09, hue)), hex(Oklch::new(0.55, 0.12, hue)));
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="420" viewBox="0 0 600 420"><rect width="600" height="420" fill="{bg}"/><circle cx="300" cy="200" r="120" fill="{dot}"/></svg>"#)
}

/// Renders every scene in both appearances into `dir`. Returns the process exit code.
pub fn run(dir: Option<&str>) -> i32 {
    let Some(dir) = dir else {
        eprintln!("usage: Transfer --snapshot <dir>");
        return 2;
    };
    if !cfg!(any(debug_assertions, feature = "snapshot")) {
        eprintln!("--snapshot renders through Rune's headless tooling: use a debug build, or build with --features snapshot");
        return 2;
    }
    let out = Path::new(dir);
    let home = out.join(".home");
    if std::fs::create_dir_all(&home).is_err() {
        eprintln!("can't write to {}", out.display());
        return 1;
    }
    let Ok(exe) = std::env::current_exe() else { return 1 };
    let side = SIDE as u32 + 2 * studio_ui::space::S6 as u32;
    let mut failed = 0;
    for theme in ["dark", "light"] {
        for (scene, _) in SCENES {
            let png = out.join(format!("shelf-{scene}-{theme}.png"));
            let status = std::process::Command::new(&exe)
                .env("TRANSFER_HOME", &home)
                .arg("--snap")
                .arg(&png)
                .args(["--scene", scene, "--theme", theme, "--size", &format!("{side}x{side}"), "--settle"])
                .status();
            match status {
                Ok(s) if s.success() => println!("{}", png.display()),
                other => {
                    failed += 1;
                    eprintln!("{scene} ({theme}) failed: {other:?}");
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&home);
    i32::from(failed > 0)
}
