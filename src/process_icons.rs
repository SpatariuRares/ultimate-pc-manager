//! Each process's icon, drawn before its name in Processes. An icon is read
//! off the UI thread ([`PathCache`]), once per app or program, and kept as
//! a texture; a process the system gives no icon for keeps the empty room.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};

use crate::path_cache::PathCache;
use crate::sampler::ProcRow;

/// The side of the square an icon is drawn in, in points.
pub const DRAW_SIZE: f32 = 16.0;
/// The side an icon is read at, in pixels: twice the drawn size, sharp on
/// a screen of two pixels per point.
const READ_SIZE: u32 = 32;

/// What finds the icon of process `p`: its app's desktop id where the
/// system names one (it never starts with `/`), else its program file.
/// None for a process without either.
pub fn key_of(p: &ProcRow) -> Option<&str> {
    p.app_id.as_deref().or((!p.exe.is_empty()).then_some(p.exe.as_str()))
}

/// The icons read so far, each as a texture once drawn.
pub struct ProcessIcons {
    cache: PathCache<Option<Arc<ColorImage>>>,
    /// Each key read: its texture, or None for a key without an icon.
    textures: HashMap<String, Option<TextureHandle>>,
}

impl Default for ProcessIcons {
    fn default() -> Self {
        ProcessIcons { cache: PathCache::new("process-icons", read), textures: HashMap::new() }
    }
}

/// Reads the icon of `key` (see [`key_of`]) at [`READ_SIZE`].
fn read(key: &str) -> Option<Arc<ColorImage>> {
    imp::icon(key, READ_SIZE).map(Arc::new)
}

impl ProcessIcons {
    /// The texture of each of `keys` whose icon is read; asks for the keys
    /// not read yet, which show nothing until they are.
    pub fn textures<'a>(&mut self, ctx: &Context, keys: impl IntoIterator<Item = &'a str>) -> HashMap<String, TextureId> {
        let keys: HashSet<&str> = keys.into_iter().collect();
        self.cache.ask(keys.iter().copied().filter(|k| !self.textures.contains_key(*k)));
        let mut ids = HashMap::new();
        for key in keys {
            if !self.textures.contains_key(key) {
                let Some(image) = self.cache.of(key) else { continue };
                let texture = image.map(|i| ctx.load_texture(format!("process-icon:{key}"), (*i).clone(), TextureOptions::LINEAR));
                self.textures.insert(key.to_string(), texture);
            }
            if let Some(Some(texture)) = self.textures.get(key) {
                ids.insert(key.to_string(), texture.id());
            }
        }
        ids
    }

    /// Icons already read, for the tests: each key with its image or None.
    #[cfg(test)]
    pub fn known(icons: Vec<(&str, Option<ColorImage>)>) -> Self {
        let me = Self::default();
        {
            let mut found = me.cache.found();
            for (key, image) in icons {
                found.by_path.insert(key.to_string(), image.map(Arc::new));
            }
        }
        me
    }
}

#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(windows)]
use windows as imp;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

    #[test]
    fn an_apps_desktop_id_finds_its_icon_before_its_program_file() {
        let row = |exe: &str, app_id: Option<&str>| ProcRow { exe: exe.into(), app_id: app_id.map(String::from), ..Default::default() };
        assert_eq!(key_of(&row("/usr/share/code/code", Some("com.microsoft.VSCode"))), Some("com.microsoft.VSCode"));
        assert_eq!(key_of(&row("/usr/bin/konsole", None)), Some("/usr/bin/konsole"));
        assert_eq!(key_of(&row("", None)), None, "a kernel thread has neither");
    }

    #[test]
    fn a_read_icon_becomes_a_texture_and_a_key_without_one_gets_none() {
        let ctx = Context::default();
        let mut icons = ProcessIcons::known(vec![("/usr/bin/one", Some(ColorImage::filled([32, 32], Color32::RED))), ("/usr/bin/none", None)]);
        let ids = icons.textures(&ctx, ["/usr/bin/one", "/usr/bin/none", "/usr/bin/one"]);
        assert_eq!(ids.keys().map(String::as_str).collect::<Vec<_>>(), ["/usr/bin/one"]);
        let again = icons.textures(&ctx, ["/usr/bin/one"]);
        assert_eq!(again["/usr/bin/one"], ids["/usr/bin/one"], "the texture is made once and kept");
    }
}
