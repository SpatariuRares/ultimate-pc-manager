//! A Chinese font for the Chinese catalog. The app's own faces (Inter,
//! Space Grotesk, see [`crate::theme`]) have no CJK glyphs and the binary
//! bundles none, so when Chinese is the active language the app borrows a
//! font the system already has: Microsoft YaHei (or SimSun) on Windows,
//! PingFang SC (or Hiragino Sans GB, Heiti SC, Songti SC) on macOS, the one
//! fontconfig picks for `zh-cn` (or Noto Sans CJK SC, WenQuanYi) on Linux.
//!
//! It is loaded once, the first frame Chinese is active, and added at the
//! end of every family: Latin text keeps Inter, and only the characters the
//! app's faces lack come from it. When none is found, the app keeps working
//! and Settings says so next to the language picker.

use std::path::Path;

/// The system whose fonts are looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
}

/// Which face of a file to use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    /// The face at this index (`0` for a plain `.ttf`/`.otf`).
    Index(u32),
    /// The first face of a collection (`.ttc`) whose name contains this
    /// text, else the first face.
    Named(&'static str),
}

/// A font file to try, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub face: Face,
}

/// A font found on the system: its file's bytes and the face to use.
pub struct Found {
    pub bytes: Vec<u8>,
    pub index: u32,
}

/// What the app asks of the system to find a font: a seam, so tests can
/// fake the files.
pub trait FontSystem {
    fn os(&self) -> Os;
    /// The Windows folder (`%WINDIR%`), when set.
    fn windows_dir(&self) -> Option<String>;
    /// What `fc-match -f '%{file}\n%{index}\n%{lang}' 'sans-serif:lang=zh-cn'`
    /// prints (Linux only).
    fn fc_match(&self) -> Option<String>;
    fn read(&self, path: &str) -> Option<Vec<u8>>;
}

/// The font files to try on `os`, best first. `fc_match` is fontconfig's
/// answer (see [`FontSystem::fc_match`]), used first when its font covers
/// Simplified Chinese.
pub fn candidates(os: Os, windows_dir: Option<&str>, fc_match: Option<&str>) -> Vec<Candidate> {
    let at = |path: String, face: Face| Candidate { path, face };
    match os {
        Os::Windows => {
            let dir = windows_dir.filter(|d| !d.is_empty()).unwrap_or("C:\\Windows").trim_end_matches('\\');
            vec![
                at(format!("{dir}\\Fonts\\msyh.ttc"), Face::Named("Microsoft YaHei")),
                at(format!("{dir}\\Fonts\\msyh.ttf"), Face::Index(0)),
                at(format!("{dir}\\Fonts\\simsun.ttc"), Face::Named("SimSun")),
            ]
        }
        Os::MacOs => [
            ("/System/Library/Fonts/PingFang.ttc", "PingFang SC"),
            ("/System/Library/Fonts/Hiragino Sans GB.ttc", "Hiragino Sans GB W3"),
            ("/System/Library/Fonts/STHeiti Medium.ttc", "Heiti SC"),
            ("/System/Library/Fonts/STHeiti Light.ttc", "Heiti SC"),
            ("/System/Library/Fonts/Supplemental/Songti.ttc", "Songti SC"),
        ]
        .into_iter()
        .map(|(path, face)| at(path.to_owned(), Face::Named(face)))
        .collect(),
        Os::Linux => {
            let mut list: Vec<Candidate> = fc_match.and_then(fontconfig_choice).into_iter().collect();
            list.extend(
                [
                    ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", "Noto Sans CJK SC"),
                    ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", "Noto Sans CJK SC"),
                    ("/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc", "Noto Sans CJK SC"),
                    ("/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc", "Noto Sans CJK SC"),
                    ("/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf", ""),
                    ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", "WenQuanYi Micro Hei"),
                    ("/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc", "WenQuanYi Micro Hei"),
                    ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", "WenQuanYi Zen Hei"),
                ]
                .into_iter()
                .map(|(path, face)| at(path.to_owned(), if face.is_empty() { Face::Index(0) } else { Face::Named(face) })),
            );
            list
        }
    }
}

/// fontconfig's file and face, when the font it matched covers `zh-cn`
/// (with no Chinese font installed it falls back to a Latin one).
fn fontconfig_choice(out: &str) -> Option<Candidate> {
    let mut lines = out.lines();
    let path = lines.next()?.trim();
    let index = lines.next()?.trim().parse().ok()?;
    let covers = lines.next().is_some_and(|langs| langs.split('|').any(|l| l.trim() == "zh-cn"));
    (covers && !path.is_empty()).then(|| Candidate { path: path.to_owned(), face: Face::Index(index) })
}

/// The first font of [`candidates`] the system has.
pub fn find(sys: &dyn FontSystem) -> Option<Found> {
    let fc = if sys.os() == Os::Linux { sys.fc_match() } else { None };
    candidates(sys.os(), sys.windows_dir().as_deref(), fc.as_deref()).into_iter().find_map(|c| {
        let bytes = sys.read(&c.path)?;
        let index = match c.face {
            Face::Index(i) => i,
            Face::Named(name) => face_named(&bytes, name).unwrap_or(0),
        };
        Some(Found { bytes, index })
    })
}

/// The index of the first face of the collection `bytes` (a `.ttc`) whose
/// full or family name contains `name`; `None` for a single font or no
/// match.
pub fn face_named(bytes: &[u8], name: &str) -> Option<u32> {
    if bytes.get(..4)? != b"ttcf" || name.is_empty() {
        return None;
    }
    let count = be32(bytes, 8)?;
    (0..count).find(|i| be32(bytes, 12 + 4 * *i as usize).is_some_and(|at| face_names(bytes, at as usize).iter().any(|n| n.contains(name))))
}

/// The family and full names (name IDs 1 and 4) of the font at `at`.
fn face_names(bytes: &[u8], at: usize) -> Vec<String> {
    let mut names = Vec::new();
    let Some(tables) = be16(bytes, at + 4) else { return names };
    let Some(table) = (0..tables as usize).map(|t| at + 12 + 16 * t).find(|r| bytes.get(*r..*r + 4) == Some(b"name")).and_then(|r| be32(bytes, r + 8)) else {
        return names;
    };
    let table = table as usize;
    let (Some(count), Some(strings)) = (be16(bytes, table + 2), be16(bytes, table + 4)) else { return names };
    for r in 0..count as usize {
        let rec = table + 6 + 12 * r;
        let (Some(platform), Some(id), Some(len), Some(off)) = (be16(bytes, rec), be16(bytes, rec + 6), be16(bytes, rec + 8), be16(bytes, rec + 10)) else { break };
        if id != 1 && id != 4 {
            continue;
        }
        let start = table + strings as usize + off as usize;
        let Some(raw) = bytes.get(start..start + len as usize) else { continue };
        match platform {
            0 | 3 => names.push(String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())),
            1 => names.push(raw.iter().map(|b| *b as char).collect()),
            _ => {}
        }
    }
    names
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// The name of the borrowed font in the font set.
pub const FONT_NAME: &str = "cjk";

/// Adds `found` at the end of every family of `fonts`, after the app's own
/// faces and egui's defaults, so it only draws what they lack.
pub fn with_cjk(fonts: &mut egui::FontDefinitions, found: Found) {
    let mut data = egui::FontData::from_owned(found.bytes);
    data.index = found.index;
    fonts.font_data.insert(FONT_NAME.into(), std::sync::Arc::new(data));
    for faces in fonts.families.values_mut() {
        if !faces.iter().any(|f| f == FONT_NAME) {
            faces.push(FONT_NAME.into());
        }
    }
}

/// Whether the catalog `code` needs a CJK font.
pub fn needs_cjk(code: &str) -> bool {
    code.eq_ignore_ascii_case("zh") || code.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("zh-"))
}

/// Where the context stands with the borrowed font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    /// Not looked for yet: Chinese has not been active.
    #[default]
    NotLooked,
    Loaded,
    /// Looked for and none found: Chinese shows as boxes.
    Missing,
}

fn status_id() -> egui::Id {
    egui::Id::new("cjk_font_status")
}

/// The borrowed font's status on `ctx`.
pub fn status(ctx: &egui::Context) -> Status {
    ctx.data(|d| d.get_temp(status_id())).unwrap_or_default()
}

/// Sets the status a page reads, for tests of pages.
#[cfg(test)]
pub fn set_status(ctx: &egui::Context, status: Status) {
    ctx.data_mut(|d| d.insert_temp(status_id(), status));
}

/// Loads the CJK font on `ctx` the first time `language` needs one (it then
/// applies from the next frame); nothing otherwise. Cheap every frame.
pub fn ensure(ctx: &egui::Context, language: &str, sys: &dyn FontSystem) {
    if !needs_cjk(language) || status(ctx) != Status::NotLooked {
        return;
    }
    let status = match find(sys) {
        Some(found) => {
            let mut fonts = crate::theme::app_fonts();
            with_cjk(&mut fonts, found);
            ctx.set_fonts(fonts);
            Status::Loaded
        }
        None => Status::Missing,
    };
    ctx.data_mut(|d| d.insert_temp(status_id(), status));
}

/// The real system's fonts.
pub struct NativeFonts;

impl FontSystem for NativeFonts {
    fn os(&self) -> Os {
        if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }

    fn windows_dir(&self) -> Option<String> {
        std::env::var("WINDIR").ok()
    }

    fn fc_match(&self) -> Option<String> {
        let out = std::process::Command::new("fc-match").args(["-f", "%{file}\\n%{index}\\n%{lang}", "sans-serif:lang=zh-cn"]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        Path::new(path).is_file().then(|| std::fs::read(path).ok()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fake {
        os: Os,
        windows_dir: Option<String>,
        fc_match: Option<String>,
        files: HashMap<String, Vec<u8>>,
    }

    impl Fake {
        fn new(os: Os, files: &[(&str, Vec<u8>)]) -> Fake {
            Fake { os, windows_dir: None, fc_match: None, files: files.iter().map(|(p, b)| (p.to_string(), b.clone())).collect() }
        }
    }

    impl FontSystem for Fake {
        fn os(&self) -> Os {
            self.os
        }
        fn windows_dir(&self) -> Option<String> {
            self.windows_dir.clone()
        }
        fn fc_match(&self) -> Option<String> {
            self.fc_match.clone()
        }
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            self.files.get(path).cloned()
        }
    }

    /// A font collection whose faces carry these full names (name ID 4,
    /// Windows platform, UTF-16BE), and nothing else.
    fn ttc(names: &[&str]) -> Vec<u8> {
        let header = 12 + 4 * names.len();
        let mut fonts: Vec<Vec<u8>> = Vec::new();
        let mut at = header;
        let mut offsets = Vec::new();
        for name in names {
            let text: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
            // Offset table (12) + one table record (16), then the name table.
            let table_at = at + 12 + 16;
            let mut f = Vec::new();
            f.extend(0x0001_0000u32.to_be_bytes());
            f.extend(1u16.to_be_bytes());
            f.extend([0u8; 6]);
            f.extend(b"name");
            f.extend(0u32.to_be_bytes());
            f.extend((table_at as u32).to_be_bytes());
            f.extend(((6 + 12 + text.len()) as u32).to_be_bytes());
            f.extend(0u16.to_be_bytes());
            f.extend(1u16.to_be_bytes());
            f.extend(18u16.to_be_bytes());
            for v in [3u16, 1, 0x409, 4, text.len() as u16, 0] {
                f.extend(v.to_be_bytes());
            }
            f.extend(text);
            offsets.push(at as u32);
            at += f.len();
            fonts.push(f);
        }
        let mut out = Vec::new();
        out.extend(b"ttcf");
        out.extend(0x0001_0000u32.to_be_bytes());
        out.extend((names.len() as u32).to_be_bytes());
        for o in offsets {
            out.extend(o.to_be_bytes());
        }
        for f in fonts {
            out.extend(f);
        }
        out
    }

    fn paths(list: &[Candidate]) -> Vec<&str> {
        list.iter().map(|c| c.path.as_str()).collect()
    }

    #[test]
    fn windows_tries_yahei_then_simsun_in_the_windows_folder() {
        let list = candidates(Os::Windows, Some("D:\\Win"), None);
        assert_eq!(paths(&list), ["D:\\Win\\Fonts\\msyh.ttc", "D:\\Win\\Fonts\\msyh.ttf", "D:\\Win\\Fonts\\simsun.ttc"]);
        assert_eq!(list[0].face, Face::Named("Microsoft YaHei"));
        assert_eq!(paths(&candidates(Os::Windows, None, None))[0], "C:\\Windows\\Fonts\\msyh.ttc", "no %WINDIR%: the usual folder");
    }

    #[test]
    fn macos_tries_pingfang_then_hiragino_heiti_and_songti() {
        let list = candidates(Os::MacOs, None, None);
        assert_eq!(
            paths(&list),
            [
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/STHeiti Medium.ttc",
                "/System/Library/Fonts/STHeiti Light.ttc",
                "/System/Library/Fonts/Supplemental/Songti.ttc",
            ]
        );
        assert_eq!(list[0].face, Face::Named("PingFang SC"));
    }

    #[test]
    fn linux_tries_fontconfigs_chinese_font_first_then_noto_and_wenquanyi() {
        let fc = "/usr/share/fonts/x/NotoSansCJK.ttc\n2\naa|ja|zh-cn|zh-tw";
        let list = candidates(Os::Linux, None, Some(fc));
        assert_eq!(list[0], Candidate { path: "/usr/share/fonts/x/NotoSansCJK.ttc".into(), face: Face::Index(2) });
        assert_eq!(list[1], Candidate { path: "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".into(), face: Face::Named("Noto Sans CJK SC") });
        assert!(paths(&list).contains(&"/usr/share/fonts/truetype/wqy/wqy-microhei.ttc"));
    }

    #[test]
    fn linux_skips_fontconfigs_answer_when_it_is_not_a_chinese_font() {
        let latin = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf\n0\naa|en|fr";
        assert_eq!(paths(&candidates(Os::Linux, None, Some(latin)))[0], "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc");
        assert_eq!(paths(&candidates(Os::Linux, None, Some("garbage")))[0], "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc");
    }

    #[test]
    fn a_collections_face_is_found_by_name() {
        let file = ttc(&["Heiti TC Medium", "Heiti SC Medium"]);
        assert_eq!(face_named(&file, "Heiti SC"), Some(1));
        assert_eq!(face_named(&file, "Heiti TC"), Some(0));
        assert_eq!(face_named(&file, "PingFang SC"), None);
        assert_eq!(face_named(b"\0\x01\0\0 a plain ttf", "Heiti SC"), None);
        assert_eq!(face_named(b"ttcf", "x"), None, "a truncated file is no match, not a panic");
    }

    #[test]
    fn the_first_font_the_system_has_is_used_with_its_simplified_face() {
        let heiti = ttc(&["Heiti TC Medium", "Heiti SC Medium"]);
        let sys = Fake::new(Os::MacOs, &[("/System/Library/Fonts/STHeiti Medium.ttc", heiti.clone()), ("/System/Library/Fonts/Supplemental/Songti.ttc", vec![1])]);
        let found = find(&sys).expect("Heiti is there");
        assert_eq!((found.index, found.bytes), (1, heiti), "STHeiti Medium, its Simplified face");
        assert!(find(&Fake::new(Os::MacOs, &[])).is_none(), "no Chinese font on the system");
    }

    #[test]
    fn windows_reads_the_fonts_of_the_windows_folder() {
        let simsun = ttc(&["SimSun", "NSimSun"]);
        let mut sys = Fake::new(Os::Windows, &[("E:\\W\\Fonts\\simsun.ttc", simsun.clone())]);
        sys.windows_dir = Some("E:\\W\\".into());
        let found = find(&sys).expect("SimSun is there");
        assert_eq!((found.index, found.bytes), (0, simsun));
    }

    #[test]
    fn linux_asks_fontconfig_and_uses_its_face_index() {
        let mut sys = Fake::new(Os::Linux, &[("/opt/cjk.ttc", vec![7]), ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", vec![8])]);
        sys.fc_match = Some("/opt/cjk.ttc\n3\nzh-cn".into());
        let found = find(&sys).unwrap();
        assert_eq!((found.index, found.bytes), (3, vec![7]), "fontconfig's file and face");
        sys.fc_match = None;
        assert_eq!(find(&sys).unwrap().bytes, [8], "no fontconfig: the common paths (WenQuanYi)");
    }

    #[test]
    fn the_cjk_font_goes_last_in_every_family_so_latin_keeps_inter() {
        let mut fonts = crate::theme::app_fonts();
        let before = fonts.families.clone();
        with_cjk(&mut fonts, Found { bytes: vec![1, 2], index: 3 });
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace, crate::theme::semibold(), crate::theme::display()] {
            let faces = &fonts.families[&family];
            assert_eq!(faces.last().map(String::as_str), Some("cjk"), "{family:?}");
            assert_eq!(faces[..faces.len() - 1], before[&family][..], "{family:?}: its faces come first, unchanged");
        }
        assert_eq!(fonts.families[&egui::FontFamily::Proportional][0], "inter");
        assert_eq!(fonts.font_data["cjk"].index, 3);
        with_cjk(&mut fonts, Found { bytes: vec![1], index: 0 });
        assert_eq!(fonts.families[&egui::FontFamily::Proportional].iter().filter(|f| *f == "cjk").count(), 1, "added once");
    }

    #[test]
    fn chinese_catalogs_need_the_cjk_font_and_others_do_not() {
        assert!(needs_cjk("zh") && needs_cjk("zh-Hans") && needs_cjk("ZH"));
        assert!(!needs_cjk("en") && !needs_cjk("it") && !needs_cjk("zhx") && !needs_cjk(""));
    }

    /// The faces of `family` the context draws with.
    fn faces_of(ctx: &egui::Context, family: egui::FontFamily) -> Vec<String> {
        crate::test_ui::run(ctx, (100.0, 100.0), vec![], |_| {});
        ctx.fonts(|f| f.definitions().families.get(&family).cloned().unwrap_or_default())
    }

    #[test]
    fn the_font_loads_only_when_chinese_becomes_active_and_once() {
        // Any real font file stands in for the system's Chinese one.
        let inter = include_bytes!("../assets/Inter-Regular.ttf").to_vec();
        let sys = Fake::new(Os::MacOs, &[("/System/Library/Fonts/Hiragino Sans GB.ttc", inter)]);
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        ensure(&ctx, "en", &sys);
        assert_eq!(status(&ctx), Status::NotLooked, "English needs no lookup");
        assert!(!faces_of(&ctx, egui::FontFamily::Proportional).contains(&"cjk".to_string()));
        ensure(&ctx, "zh", &sys);
        assert_eq!(status(&ctx), Status::Loaded);
        let faces = faces_of(&ctx, egui::FontFamily::Proportional);
        assert_eq!((faces[0].as_str(), faces.last().map(String::as_str)), ("inter", Some("cjk")), "applied without a restart: {faces:?}");
        ensure(&ctx, "zh", &Fake::new(Os::MacOs, &[]));
        assert_eq!(status(&ctx), Status::Loaded, "looked for once");
    }

    #[test]
    fn with_no_chinese_font_the_app_keeps_its_faces_and_says_missing() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        ensure(&ctx, "zh", &Fake::new(Os::Linux, &[]));
        assert_eq!(status(&ctx), Status::Missing);
        assert!(!faces_of(&ctx, egui::FontFamily::Proportional).contains(&"cjk".to_string()));
    }

    /// Draws Chinese with the font this machine lends (`--ignored`).
    #[test]
    #[ignore]
    fn the_native_system_font_draws_chinese() {
        let ctx = crate::test_ui::context(crate::theme::Mode::Dark);
        let id = egui::FontId::proportional(14.0);
        faces_of(&ctx, egui::FontFamily::Proportional);
        assert!(!ctx.fonts_mut(|f| f.has_glyphs(&id, "中文")), "the app's faces have no Chinese");
        ensure(&ctx, "zh", &NativeFonts);
        assert_eq!(status(&ctx), Status::Loaded);
        faces_of(&ctx, egui::FontFamily::Proportional);
        assert!(ctx.fonts_mut(|f| f.has_glyphs(&id, "设置中文")), "Chinese drawn with the system font");
    }
}
