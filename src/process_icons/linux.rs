//! Linux: a process's icon is the one its desktop entry names (`Icon=`):
//! the entry of its app's desktop id, else the entry that launches its
//! program. The name is a file, or an icon the themes resolve: the user's
//! theme, the themes it inherits, then hicolor, then the `pixmaps` folders.
//! Theme icons are PNG or SVG.

use std::collections::HashSet;
use std::sync::OnceLock;

use egui::ColorImage;
use resvg::{tiny_skia, usvg};

use crate::fs_root::FsRoot;
use crate::version_info::linux::{data_dirs, icon_in, icon_of_app_in};

/// The icon of `key` (an app's desktop id, or a program file) read at
/// `size` pixels square.
pub fn icon(key: &str, size: u32) -> Option<ColorImage> {
    static PLACES: OnceLock<Places> = OnceLock::new();
    let root = FsRoot::system();
    let places = PLACES.get_or_init(|| Places::of(&root, &|name| std::env::var(name).ok()));
    let file = icon_file_in(&root, places, key, size)?;
    decode(&std::fs::read(root.path(&file)).ok()?, file.ends_with(".svg"), size)
}

/// Where this system keeps desktop entries and icons, read once.
struct Places {
    /// The folders of the desktop entries.
    applications: Vec<String>,
    /// The folders holding icon themes, most important first.
    icon_dirs: Vec<String>,
    /// The folders of the icons outside any theme.
    pixmaps: Vec<String>,
    /// The themes searched, in order.
    themes: Vec<Theme>,
}

/// An icon theme: its name and its folders of icons.
struct Theme {
    name: String,
    dirs: Vec<ThemeDir>,
}

/// One folder of a theme: the size of its icons, or scalable ones.
struct ThemeDir {
    path: String,
    size: u32,
    scalable: bool,
}

impl Places {
    fn of(root: &FsRoot, env: &dyn Fn(&str) -> Option<String>) -> Self {
        let data = data_dirs(env);
        let home = env("HOME").filter(|h| !h.is_empty()).map(|h| h.trim_end_matches('/').to_string());
        let icon_dirs: Vec<String> = home.iter().map(|h| format!("{h}/.icons")).chain(data.iter().map(|d| format!("{d}/icons"))).collect();
        let mut places = Places {
            applications: data.iter().map(|d| format!("{d}/applications")).collect(),
            pixmaps: data.iter().map(|d| format!("{d}/pixmaps")).collect(),
            icon_dirs,
            themes: Vec::new(),
        };
        let mut seen = HashSet::new();
        if let Some(theme) = user_theme(root, env, home.as_deref()) {
            places.add_theme(root, &theme, &mut seen);
        }
        // hicolor is every theme's last fallback.
        seen.remove("hicolor");
        places.themes.retain(|t| t.name != "hicolor");
        places.add_theme(root, "hicolor", &mut seen);
        places
    }

    /// Adds theme `name`, then the themes it inherits, depth first.
    fn add_theme(&mut self, root: &FsRoot, name: &str, seen: &mut HashSet<String>) {
        if !seen.insert(name.to_string()) {
            return;
        }
        let Some(index) = self.icon_dirs.iter().find_map(|d| root.read(&format!("{d}/{name}/index.theme"))) else { return };
        let listed = |key: &str| ini_value(&index, "Icon Theme", key).unwrap_or_default();
        let dirs = [listed("Directories"), listed("ScaledDirectories")]
            .iter()
            .flat_map(|l| l.split(',').map(str::trim).filter(|d| !d.is_empty()).map(String::from).collect::<Vec<_>>())
            .map(|path| {
                let number = |key: &str, or: u32| ini_value(&index, &path, key).and_then(|v| v.parse().ok()).unwrap_or(or);
                let scalable = ini_value(&index, &path, "Type").as_deref() == Some("Scalable");
                ThemeDir { size: number("Size", 0) * number("Scale", 1), scalable, path }
            })
            .collect();
        self.themes.push(Theme { name: name.to_string(), dirs });
        for parent in listed("Inherits").split(',').map(str::trim).filter(|p| !p.is_empty()) {
            self.add_theme(root, parent, seen);
        }
    }
}

/// The icon theme the user chose: KDE's (`kdeglobals`), else GTK's
/// (`settings.ini`).
fn user_theme(root: &FsRoot, env: &dyn Fn(&str) -> Option<String>, home: Option<&str>) -> Option<String> {
    let config = env("XDG_CONFIG_HOME").filter(|c| !c.is_empty()).or_else(|| home.map(|h| format!("{h}/.config")))?;
    let read = |file: &str, section: &str, key: &str| root.read(&format!("{config}/{file}")).and_then(|text| ini_value(&text, section, key));
    read("kdeglobals", "Icons", "Theme")
        .or_else(|| read("gtk-4.0/settings.ini", "Settings", "gtk-icon-theme-name"))
        .or_else(|| read("gtk-3.0/settings.ini", "Settings", "gtk-icon-theme-name"))
        .filter(|t| !t.is_empty())
}

/// The value of `key` in the `[section]` of an INI text.
fn ini_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = name == section;
        } else if inside {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

/// The file (from the root) of the icon of `key`, the one fittest for
/// `size`.
fn icon_file_in(root: &FsRoot, places: &Places, key: &str, size: u32) -> Option<String> {
    let name = if key.starts_with('/') {
        icon_in(root, &places.applications, key)?
    } else {
        // An app without an entry of its id often has an icon of that name.
        icon_of_app_in(root, &places.applications, key).unwrap_or_else(|| key.to_string())
    };
    if name.starts_with('/') {
        return root.probe(&name).then_some(name);
    }
    let name = name.strip_suffix(".png").or_else(|| name.strip_suffix(".svg")).unwrap_or(&name);
    places.themes.iter().find_map(|theme| in_theme(root, places, theme, name, size)).or_else(|| {
        places.pixmaps.iter().flat_map(|d| ["png", "svg"].map(|ext| format!("{d}/{name}.{ext}"))).find(|f| root.probe(f))
    })
}

/// Icon `name` in `theme`: an SVG of a scalable folder, else the smallest
/// at least `size`, else the largest; the first found on a tie. A PNG
/// counts at its folder's size even in a folder the theme calls scalable
/// (hicolor's 256x256 is one).
fn in_theme(root: &FsRoot, places: &Places, theme: &Theme, name: &str, size: u32) -> Option<String> {
    let mut found = Vec::new();
    for dir in &theme.dirs {
        for base in &places.icon_dirs {
            for ext in ["png", "svg"] {
                let file = format!("{base}/{}/{}/{name}.{ext}", theme.name, dir.path);
                if root.probe(&file) {
                    let rank = match () {
                        _ if dir.scalable && ext == "svg" => (0, 0),
                        _ if dir.size >= size => (1, dir.size - size),
                        _ => (2, size - dir.size),
                    };
                    found.push((rank, found.len(), file));
                }
            }
        }
    }
    found.into_iter().min().map(|(_, _, file)| file)
}

/// The icon in `bytes`, an SVG or a PNG, as a `size` pixels square image.
fn decode(bytes: &[u8], svg: bool, size: u32) -> Option<ColorImage> {
    let side = [size as usize; 2];
    if svg {
        let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).ok()?;
        let (w, h) = (tree.size().width(), tree.size().height());
        let scale = size as f32 / w.max(h);
        let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
        let centre = tiny_skia::Transform::from_scale(scale, scale).post_translate((size as f32 - w * scale) / 2.0, (size as f32 - h * scale) / 2.0);
        resvg::render(&tree, centre, &mut pixmap.as_mut());
        return Some(ColorImage::from_rgba_premultiplied(side, pixmap.data()));
    }
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?.to_rgba8();
    let image = if image.dimensions() == (size, size) { image } else { image::imageops::resize(&image, size, size, image::imageops::FilterType::Triangle) };
    Some(ColorImage::from_rgba_unmultiplied(side, image.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;
    use egui::Color32;

    fn places() -> (FsRoot, Places) {
        let root = fixture("icons");
        let env = |name: &str| (name == "HOME").then(|| "/home/u".to_string());
        let places = Places::of(&root, &env);
        (root, places)
    }

    fn file_of(key: &str) -> Option<String> {
        let (root, places) = places();
        icon_file_in(&root, &places, key, 32)
    }

    #[test]
    fn the_users_theme_is_searched_then_the_themes_it_inherits_then_hicolor() {
        let (_, places) = places();
        let names: Vec<&str> = places.themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["breeze-dark", "breeze", "hicolor"], "kdeglobals [Icons] Theme=breeze-dark; hicolor once, last");
    }

    #[test]
    fn gtks_theme_is_the_users_without_kdes() {
        let root = fixture("icons");
        let env = |name: &str| match name {
            "HOME" => Some("/home/u".to_string()),
            "XDG_CONFIG_HOME" => Some("/nowhere".to_string()),
            _ => None,
        };
        assert_eq!(user_theme(&root, &env, Some("/home/u")), None, "no config there");
        assert_eq!(ini_value("[Settings]\ngtk-icon-theme-name = Papirus\n", "Settings", "gtk-icon-theme-name").as_deref(), Some("Papirus"));
    }

    #[test]
    fn an_apps_id_names_its_entry_whose_icon_the_themes_resolve() {
        assert_eq!(file_of("com.example.Editor").as_deref(), Some("/usr/share/icons/hicolor/48x48/apps/com.example.Editor.png"), "48 is the smallest at least 32, before 256 and 16");
    }

    #[test]
    fn a_program_finds_its_icon_through_the_entry_that_launches_it() {
        assert_eq!(file_of("/opt/editor/editor").as_deref(), Some("/usr/share/icons/hicolor/48x48/apps/com.example.Editor.png"));
        assert_eq!(file_of("/usr/bin/viewer").as_deref(), Some("/usr/share/icons/breeze/apps/48/viewer.svg"), "an inherited theme, its scalable icon first");
        assert_eq!(file_of("/usr/bin/logotool").as_deref(), Some("/opt/logotool/logo.png"), "Icon= a file");
    }

    #[test]
    fn an_icon_outside_the_themes_is_found_in_pixmaps_and_an_id_without_entry_by_its_name() {
        assert_eq!(file_of("/usr/bin/oldtool").as_deref(), Some("/usr/share/pixmaps/oldtool.png"));
        assert_eq!(file_of("steam").as_deref(), Some("/home/u/.local/share/icons/hicolor/scalable/apps/steam.svg"), "the user's hicolor folder");
    }

    #[test]
    fn a_process_without_an_entry_or_icon_has_none() {
        assert_eq!(file_of("/usr/bin/ssh"), None);
        assert_eq!(file_of("no.such.App"), None);
    }

    #[test]
    fn a_png_and_an_svg_are_read_at_the_size_asked() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 30, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encodes");
        let read = decode(&png, false, 32).expect("a PNG");
        assert_eq!(read.size, [32, 32]);
        assert_eq!(read.pixels[16 * 32 + 16], Color32::from_rgb(200, 30, 30));

        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><rect width="48" height="48" fill="#1e90ff"/></svg>"##;
        let read = decode(svg, true, 32).expect("an SVG");
        assert_eq!(read.size, [32, 32]);
        assert_eq!(read.pixels[16 * 32 + 16], Color32::from_rgb(0x1e, 0x90, 0xff));

        assert!(decode(b"not an image", false, 32).is_none() && decode(b"<nope", true, 32).is_none());
    }
}
