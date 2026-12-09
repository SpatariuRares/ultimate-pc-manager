//! Equivalents: a curated table linking the ids one app has in each
//! catalog (for example `Mozilla.Firefox` in winget, `firefox` in Homebrew's
//! casks, `org.mozilla.firefox` in Flatpak and `firefox` as a native package
//! through PackageKit). A bundle written on another system opens with each
//! entry matched to its equivalent on a source this PC has, or marked as
//! having no equivalent (owner decision, 2026-12-07, #321; ticket #325). The
//! same table serves Windows, macOS and Linux (spec story 50). Apps not in
//! the table have no equivalent.
//!
//! The table is data only. To add an app, add a line to [`TABLE`] with its
//! name and its id in each catalog that has it; the tests check every id
//! against its catalog's rules.

use crate::system::System;

use super::catalog::Sources;

/// One app and its id in each catalog that has it, as `(catalog, id)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct App {
    pub name: &'static str,
    pub ids: &'static [(&'static str, &'static str)],
}

/// The well-known apps, with their ids in winget, Homebrew (`cask` or
/// `formula`), Flatpak and, where the main distributions share one name,
/// as a native package (`packagekit`).
#[rustfmt::skip]
pub const TABLE: &[App] = &[
    App { name: "Firefox", ids: &[("winget", "Mozilla.Firefox"), ("cask", "firefox"), ("flatpak", "org.mozilla.firefox"), ("packagekit", "firefox")] },
    App { name: "Thunderbird", ids: &[("winget", "Mozilla.Thunderbird"), ("cask", "thunderbird"), ("flatpak", "org.mozilla.Thunderbird"), ("packagekit", "thunderbird")] },
    App { name: "Google Chrome", ids: &[("winget", "Google.Chrome"), ("cask", "google-chrome"), ("flatpak", "com.google.Chrome")] },
    App { name: "Microsoft Edge", ids: &[("winget", "Microsoft.Edge"), ("cask", "microsoft-edge"), ("flatpak", "com.microsoft.Edge")] },
    App { name: "Brave", ids: &[("winget", "Brave.Brave"), ("cask", "brave-browser"), ("flatpak", "com.brave.Browser")] },
    App { name: "VLC", ids: &[("winget", "VideoLAN.VLC"), ("cask", "vlc"), ("flatpak", "org.videolan.VLC"), ("packagekit", "vlc")] },
    App { name: "GIMP", ids: &[("winget", "GIMP.GIMP"), ("cask", "gimp"), ("flatpak", "org.gimp.GIMP"), ("packagekit", "gimp")] },
    App { name: "Inkscape", ids: &[("winget", "Inkscape.Inkscape"), ("cask", "inkscape"), ("flatpak", "org.inkscape.Inkscape"), ("packagekit", "inkscape")] },
    App { name: "Krita", ids: &[("winget", "KDE.Krita"), ("cask", "krita"), ("flatpak", "org.kde.krita"), ("packagekit", "krita")] },
    App { name: "Blender", ids: &[("winget", "BlenderFoundation.Blender"), ("cask", "blender"), ("flatpak", "org.blender.Blender"), ("packagekit", "blender")] },
    App { name: "Audacity", ids: &[("winget", "Audacity.Audacity"), ("cask", "audacity"), ("flatpak", "org.audacityteam.Audacity"), ("packagekit", "audacity")] },
    App { name: "OBS Studio", ids: &[("winget", "OBSProject.OBSStudio"), ("cask", "obs"), ("flatpak", "com.obsproject.Studio"), ("packagekit", "obs-studio")] },
    App { name: "Kdenlive", ids: &[("winget", "KDE.Kdenlive"), ("cask", "kdenlive"), ("flatpak", "org.kde.kdenlive"), ("packagekit", "kdenlive")] },
    App { name: "Shotcut", ids: &[("winget", "Meltytech.Shotcut"), ("cask", "shotcut"), ("flatpak", "org.shotcut.Shotcut")] },
    App { name: "darktable", ids: &[("winget", "darktable.darktable"), ("cask", "darktable"), ("flatpak", "org.darktable.Darktable"), ("packagekit", "darktable")] },
    App { name: "LibreOffice", ids: &[("winget", "TheDocumentFoundation.LibreOffice"), ("cask", "libreoffice"), ("flatpak", "org.libreoffice.LibreOffice"), ("packagekit", "libreoffice")] },
    App { name: "ONLYOFFICE", ids: &[("winget", "ONLYOFFICE.DesktopEditors"), ("cask", "onlyoffice"), ("flatpak", "org.onlyoffice.desktopeditors")] },
    App { name: "Visual Studio Code", ids: &[("winget", "Microsoft.VisualStudioCode"), ("cask", "visual-studio-code"), ("flatpak", "com.visualstudio.code")] },
    App { name: "VSCodium", ids: &[("winget", "VSCodium.VSCodium"), ("cask", "vscodium"), ("flatpak", "com.vscodium.codium")] },
    App { name: "Spotify", ids: &[("winget", "Spotify.Spotify"), ("cask", "spotify"), ("flatpak", "com.spotify.Client")] },
    App { name: "Discord", ids: &[("winget", "Discord.Discord"), ("cask", "discord"), ("flatpak", "com.discordapp.Discord")] },
    App { name: "Slack", ids: &[("winget", "SlackTechnologies.Slack"), ("cask", "slack"), ("flatpak", "com.slack.Slack")] },
    App { name: "Zoom", ids: &[("winget", "Zoom.Zoom"), ("cask", "zoom"), ("flatpak", "us.zoom.Zoom")] },
    App { name: "Telegram", ids: &[("winget", "Telegram.TelegramDesktop"), ("cask", "telegram-desktop"), ("flatpak", "org.telegram.desktop")] },
    App { name: "Signal", ids: &[("winget", "OpenWhisperSystems.Signal"), ("cask", "signal"), ("flatpak", "org.signal.Signal")] },
    App { name: "Element", ids: &[("winget", "Element.Element"), ("cask", "element"), ("flatpak", "im.riot.Riot")] },
    App { name: "Steam", ids: &[("winget", "Valve.Steam"), ("cask", "steam"), ("flatpak", "com.valvesoftware.Steam")] },
    App { name: "KeePassXC", ids: &[("winget", "KeePassXCTeam.KeePassXC"), ("cask", "keepassxc"), ("flatpak", "org.keepassxc.KeePassXC"), ("packagekit", "keepassxc")] },
    App { name: "Bitwarden", ids: &[("winget", "Bitwarden.Bitwarden"), ("cask", "bitwarden"), ("flatpak", "com.bitwarden.desktop")] },
    App { name: "Obsidian", ids: &[("winget", "Obsidian.Obsidian"), ("cask", "obsidian"), ("flatpak", "md.obsidian.Obsidian")] },
    App { name: "Joplin", ids: &[("winget", "Joplin.Joplin"), ("cask", "joplin"), ("flatpak", "net.cozic.joplin_desktop")] },
    App { name: "Zotero", ids: &[("winget", "DigitalScholar.Zotero"), ("cask", "zotero"), ("flatpak", "org.zotero.Zotero")] },
    App { name: "Calibre", ids: &[("winget", "calibre.calibre"), ("cask", "calibre"), ("flatpak", "com.calibre_ebook.calibre"), ("packagekit", "calibre")] },
    App { name: "Transmission", ids: &[("winget", "Transmission.Transmission"), ("cask", "transmission"), ("flatpak", "com.transmissionbt.Transmission")] },
    App { name: "qBittorrent", ids: &[("winget", "qBittorrent.qBittorrent"), ("cask", "qbittorrent"), ("flatpak", "org.qbittorrent.qBittorrent"), ("packagekit", "qbittorrent")] },
    App { name: "DBeaver Community", ids: &[("winget", "dbeaver.dbeaver"), ("cask", "dbeaver-community"), ("flatpak", "io.dbeaver.DBeaverCommunity")] },
    App { name: "Postman", ids: &[("winget", "Postman.Postman"), ("cask", "postman"), ("flatpak", "com.getpostman.Postman")] },
];

/// Whether `catalog` is one some system's sources serve: an entry of it
/// that this PC cannot install is another system's app, matched through
/// the table. A catalog no system serves (`scoop`) is simply not available.
pub fn of_a_system(catalog: &str) -> bool {
    System::ALL.iter().any(|system| Sources::on(*system).of(catalog).is_some())
}

/// The equivalent on this PC of the package `id` of `catalog`: the first
/// id in its table line whose catalog one of `sources` serves and which is
/// not among `inactive`. The same on every system (spec story 50). None
/// when the app is not in the table.
pub fn equivalent(catalog: &str, id: &str, sources: Sources, inactive: &[String]) -> Option<(&'static str, &'static str)> {
    let app = TABLE.iter().find(|a| a.ids.iter().any(|(c, i)| c.eq_ignore_ascii_case(catalog) && i.eq_ignore_ascii_case(id)))?;
    app.ids.iter().copied().find(|(c, _)| sources.of(c).is_some() && !inactive.iter().any(|x| x.eq_ignore_ascii_case(c)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::package_manager::bundle::check_token;
    use crate::addons::package_manager::{flatpak, homebrew, packagekit};

    /// A winget id: `Publisher.Name`, at least two dot-separated parts.
    fn winget_id(id: &str) -> bool {
        id.split('.').count() >= 2 && id.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+')))
    }

    /// A Homebrew formula or cask token: lower case, digits and `-@._+`.
    fn homebrew_token(id: &str) -> bool {
        id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '@' | '.' | '_' | '+'))
    }

    /// A Flatpak application id: reverse DNS, at least three parts, each
    /// starting with a letter or `_`, then letters, digits, `_` or `-`.
    fn flatpak_id(id: &str) -> bool {
        id.len() <= 255
            && id.split('.').count() >= 3
            && id.split('.').all(|p| p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))
    }

    #[test]
    fn every_id_in_the_table_follows_its_catalogs_rules() {
        assert!(TABLE.len() >= 20, "a few dozen well-known apps");
        for app in TABLE {
            assert!(!app.name.trim().is_empty());
            assert!(app.ids.len() >= 2, "{} links ids across catalogs", app.name);
            for (catalog, id) in app.ids {
                assert_eq!(check_token("id", id), Ok(()), "{} {catalog} {id}: a bundle may hold it", app.name);
                let valid = match *catalog {
                    "winget" => winget_id(id),
                    homebrew::CASK | homebrew::FORMULA => homebrew_token(id),
                    flatpak::CATALOG => flatpak_id(id),
                    packagekit::CATALOG => packagekit::valid_name(id),
                    other => panic!("{}: unknown catalog {other}", app.name),
                };
                assert!(valid, "{}: {catalog} id {id:?} follows its catalog's rules", app.name);
            }
        }
    }

    #[test]
    fn an_id_and_an_app_appear_once() {
        for (i, app) in TABLE.iter().enumerate() {
            assert!(TABLE[..i].iter().all(|a| !a.name.eq_ignore_ascii_case(app.name)), "{} twice", app.name);
            for (catalog, id) in app.ids {
                let lines = TABLE.iter().filter(|a| a.ids.iter().any(|(c, i)| c == catalog && i.eq_ignore_ascii_case(id))).count();
                assert_eq!(lines, 1, "{catalog} {id} is in one line");
                assert_eq!(app.ids.iter().filter(|(c, _)| c == catalog).count(), 1, "{}: one id per catalog", app.name);
            }
        }
    }

    fn linux() -> Sources {
        Sources::on(System::Linux)
    }

    #[test]
    fn on_linux_a_winget_or_homebrew_id_in_the_table_matches_its_flatpak_id() {
        assert_eq!(equivalent("winget", "Mozilla.Firefox", linux(), &[]), Some(("flatpak", "org.mozilla.firefox")));
        assert_eq!(equivalent("winget", "mozilla.firefox", linux(), &[]), Some(("flatpak", "org.mozilla.firefox")), "winget ids ignore case");
        assert_eq!(equivalent("cask", "firefox", linux(), &[]), Some(("flatpak", "org.mozilla.firefox")));
        assert_eq!(equivalent("winget", "VideoLAN.VLC", linux(), &[]), Some(("flatpak", "org.videolan.VLC")));
    }

    #[test]
    fn an_app_not_in_the_table_or_without_a_linux_id_has_no_equivalent() {
        assert_eq!(equivalent("winget", "Vendor.Unknown", linux(), &[]), None);
        assert_eq!(equivalent("msstore", "9NBLGGH4VVNH", linux(), &[]), None);
        assert_eq!(equivalent("scoop", "firefox", linux(), &[]), None, "the catalog must match too");
    }

    #[test]
    fn an_equivalent_on_a_catalog_inactive_on_this_pc_is_not_used() {
        assert_eq!(equivalent("winget", "Spotify.Spotify", linux(), &["flatpak".to_string()]), None);
        assert_eq!(equivalent("winget", "Mozilla.Firefox", linux(), &["flatpak".to_string(), "packagekit".to_string()]), None);
    }

    #[test]
    fn on_windows_and_macos_another_systems_id_matches_its_winget_or_homebrew_id() {
        let (windows, mac) = (Sources::on(System::Windows), Sources::on(System::MacOs));
        assert_eq!(equivalent("cask", "firefox", windows, &[]), Some(("winget", "Mozilla.Firefox")));
        assert_eq!(equivalent("flatpak", "org.videolan.VLC", windows, &[]), Some(("winget", "VideoLAN.VLC")));
        assert_eq!(equivalent("winget", "Mozilla.Firefox", mac, &[]), Some(("cask", "firefox")));
        assert_eq!(equivalent("packagekit", "gimp", mac, &[]), Some(("cask", "gimp")));
        assert_eq!(equivalent("cask", "firefox", windows, &["winget".to_string()]), None, "an inactive catalog");
        assert_eq!(equivalent("flatpak", "org.example.Unknown", windows, &[]), None);
    }

    #[test]
    fn a_native_package_name_matches_like_the_other_ids() {
        assert_eq!(equivalent("winget", "KeePassXCTeam.KeePassXC", linux(), &["flatpak".to_string()]), Some(("packagekit", "keepassxc")), "the native package when Flatpak is off");
        assert_eq!(equivalent("winget", "Mozilla.Firefox", linux(), &[]), Some(("flatpak", "org.mozilla.firefox")), "Flatpak first, as before");
    }

    #[test]
    fn only_the_catalogs_of_some_system_are_another_systems() {
        for catalog in ["winget", "msstore", "cask", "formula", "flatpak", "packagekit", "snap"] {
            assert!(of_a_system(catalog), "{catalog}");
        }
        assert!(!of_a_system("scoop"));
    }
}
