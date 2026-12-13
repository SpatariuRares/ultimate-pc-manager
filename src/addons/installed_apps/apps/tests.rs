//! The installed apps' tests: sources, scopes, winget, usage, folders, the hub.

use super::*;
use crate::platform::uninstaller::split_command;
use crate::platform::Launch;

fn entry(key: &str, source: Source, user_scope: bool, bits32: bool) -> App {
    App { key: key.into(), source, user_scope, bits32, ..Default::default() }
}

#[test]
fn panel_values_are_right_for_each_registry_view_and_store_apps() {
    let machine64 = entry("HKLM\\Audacity_is1", Source::Registry, false, false);
    let machine32 = entry("HKLM32\\7-Zip", Source::Registry, false, true);
    let user = entry("HKCU\\Discord", Source::Registry, true, false);
    let msi = entry("HKLM\\{23170F69-40C1-2702-2409-000001000000}", Source::Msi, false, false);
    let msix = entry("MSIX\\Microsoft.WindowsCalculator_11.2_x64__8wekyb3d8bbwe", Source::Msix, true, false);

    assert_eq!(machine64.scope_text(), "Machine: everyone on this PC");
    assert_eq!(machine32.scope_text(), "Machine: everyone on this PC \u{00b7} 32-bit");
    assert_eq!(user.scope_text(), "Current user");
    assert_eq!(msi.scope_text(), "Machine: everyone on this PC");
    assert_eq!(msix.scope_text(), "Current user");

    assert_eq!(machine64.source.english_label(), "Registry");
    assert_eq!(machine32.source.english_label(), "Registry");
    assert_eq!(user.source.english_label(), "Registry");
    assert_eq!(msi.source.english_label(), "MSI");
    assert_eq!(msix.source.english_label(), "MSIX");

    assert_eq!(machine64.registry_key(), "Audacity_is1");
    assert_eq!(machine32.registry_key(), "7-Zip");
    assert_eq!(user.registry_key(), "Discord");
    assert_eq!(msi.registry_key(), "{23170F69-40C1-2702-2409-000001000000}");
    assert_eq!(msix.registry_key(), "", "Store apps have no uninstall registry key");
}

const LIST: &str = "   - \r   \\ \rName                       Id                               Version   Available Source\n\
-------------------------------------------------------------------------------------------\n\
AMD Chipset Software       ARP\\Machine\\X86\\AMD_Chipse       7.06.24\n\
Antigravity 2.5.0          Google.Antigravity               2.5.0     2.32.1    winget\n\
Canva                      XP8K17RNMM8MTN                   1.119.0   1.128.0   msstore\n\
Xbox TCUI                  MSIX\\Xbox.TCUI_1.24_x64__8       1.24.1\n";

#[test]
fn matches_winget_rows_to_apps() {
    let mut apps = vec![
        App { key: "HKLM32\\AMD_Chipset_IODrivers".into(), name: "AMD Chipset Software".into(), ..Default::default() },
        App { key: "HKCU\\Antigravity".into(), name: "Antigravity 2.5.0".into(), version: "2.5.0".into(), ..Default::default() },
        App { key: "MSIX\\Canva_1.119.0_x64__abc".into(), name: "Canva".into(), source: Source::Msix, ..Default::default() },
    ];
    match_winget(&mut apps, &parse_winget_table(LIST));
    assert!(!apps[0].has_update());
    assert_eq!((apps[1].winget_id.as_str(), apps[1].available.as_str()), ("Google.Antigravity", "2.32.1"));
    assert_eq!((apps[2].winget_id.as_str(), apps[2].winget_source.as_str()), ("XP8K17RNMM8MTN", "msstore"));
}

#[test]
fn splits_command_lines() {
    assert_eq!(split_command("\"C:\\Program Files\\X\\unins000.exe\" /SILENT"), ("C:\\Program Files\\X\\unins000.exe".into(), "/SILENT".into()));
    assert_eq!(split_command("C:\\Program Files\\Y Z\\uninst.exe /S"), ("C:\\Program Files\\Y Z\\uninst.exe".into(), "/S".into()));
    assert_eq!(split_command("MsiExec.exe /X{1234}"), ("MsiExec.exe".into(), "/X{1234}".into()));
}

#[test]
fn nested_app_folders_are_not_counted_twice() {
    let all = vec![r"C:\Program Files (x86)\GOG Galaxy\".to_string(), r"C:\Program Files (x86)\GOG Galaxy\Games\Kerbal Space Program\".to_string(), r"C:\Program Files (x86)\GOG GalaxyX".to_string()];
    assert_eq!(nested_folders(r"C:\Program Files (x86)\GOG Galaxy\", &all), vec![r"c:\program files (x86)\gog galaxy\games\kerbal space program".to_string()]);
    assert!(nested_folders(r"C:\Program Files (x86)\GOG Galaxy\Games\Kerbal Space Program", &all).is_empty());
}

#[test]
fn unhides_user_assist_names() {
    assert_eq!(rot13("Zvpebfbsg.JvaqbjfPnyphyngbe_8jrxlo3q8oojr!Ncc"), "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App");
}

#[test]
fn cleans_icon_paths() {
    assert_eq!(clean_path("\"C:\\A\\b.exe\",0"), "C:\\A\\b.exe");
    assert_eq!(clean_path("C:\\A\\b.exe,-101"), "C:\\A\\b.exe");
}

#[test]
fn usage_follows_shortcuts_and_packages() {
    let mut apps = vec![
        App { key: "HKCU\\Discord".into(), name: "Discord".into(), ..Default::default() },
        App { key: "MSIX\\Calc".into(), name: "Calculator".into(), source: Source::Msix, family: "Microsoft.WindowsCalculator_8wekyb3d8bbwe".into(), ..Default::default() },
    ];
    let links = vec![Link { path: "c:\\start\\discord.lnk".into(), name: "Discord".into(), target: "c:\\users\\me\\appdata\\local\\discord\\update.exe".into(), aumid: "com.squirrel.Discord.Discord".into() }];
    let usage = vec![
        Opened { what: "com.squirrel.Discord.Discord".into(), when: 100, count: 2 },
        Opened { what: "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(), when: 200, count: 1 },
    ];
    apply_usage(&mut apps, &usage, &links);
    assert_eq!(apps[0].last_used, Some(100));
    assert_eq!(apps[1].last_used, Some(200));
}

fn wait_until_idle(hub: &Hub) {
    for _ in 0..1000 {
        if hub.lock().busy.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the job did not finish");
}

#[cfg(not(windows))]
#[test]
fn checking_for_updates_where_winget_is_not_available_starts_nothing() {
    let (ctx, runner) = AddonContext::recording();
    let hub = Hub::new(ctx);
    hub.check_updates();
    wait_until_idle(&hub);
    assert!(runner.launches().is_empty(), "no winget is started: {:?}", runner.launches());
    assert!(hub.lock().message.as_ref().is_some_and(|(_, error)| *error), "the failure is shown");
}

// Windows only: updates are winget's (elsewhere see the test above).
#[cfg(windows)]
#[test]
fn checking_for_updates_asks_winget_through_the_context() {
    let (ctx, runner) = AddonContext::recording();
    let hub = Hub::new(ctx);
    hub.check_updates();
    wait_until_idle(&hub);
    let winget: Vec<Vec<String>> = runner.launches().into_iter().filter_map(|l| match l {
        Launch::Run { program, args, .. } if program == "winget" => Some(args),
        _ => None,
    }).collect();
    assert_eq!(winget, [["list", "--accept-source-agreements", "--disable-interactivity"]]);
    assert_eq!(runner.launches().len(), 1, "winget only");
    assert!(hub.lock().message.as_ref().is_some_and(|(_, error)| *error), "the failure is shown");
}

#[test]
fn uninstalling_launches_only_through_the_context() {
    let (ctx, runner) = AddonContext::recording();
    // No app is re-read from the system afterwards (the bundles of a Mac would ask Spotlight).
    let hub = Hub::new(ctx).with_registry(Vec::new);
    hub.lock().apps = vec![
        App { key: "MSIX\\Pkg_1.0_x64__abc".into(), name: "Store app".into(), source: Source::Msix, package: "Pkg_1.0_x64__abc".into(), ..Default::default() },
        App { key: "HKCU\\NotReallyInstalled".into(), name: "Tool".into(), uninstall: "uninst.exe /S".into(), ..Default::default() },
    ];
    hub.uninstall(vec!["MSIX\\Pkg_1.0_x64__abc".into(), "HKCU\\NotReallyInstalled".into()]);
    wait_until_idle(&hub);
    let launches = runner.launches();
    let powershell = |l: &Launch| matches!(l, Launch::Run { program, .. } if program == "powershell.exe");
    let rest = if cfg!(windows) {
        // The Store package is removed with PowerShell first.
        assert!(matches!(&launches[0], Launch::Run { program, args, .. } if program == "powershell.exe" && args.ends_with(&["-Package".to_string(), "Pkg_1.0_x64__abc".to_string()])), "{launches:?}");
        &launches[1..]
    } else {
        &launches[..]
    };
    assert_eq!(rest[0], Launch::StartAndWait { program: "uninst.exe".into(), args: vec!["/S".into()] });
    // Then the list is read again, Store apps through PowerShell.
    assert!(rest[1..].iter().all(powershell), "{launches:?}");
}

#[test]
#[ignore]
fn lists_this_pc() {
    let t = std::time::Instant::now();
    let mut apps = Listing::from(system::list_registry()).apps;
    println!("registry: {} in {:?}", apps.len(), t.elapsed());
    let (msix, links) = system::list_msix_and_links(&AddonContext::system(crate::availability::Availability::this_system()));
    println!("msix: {} links: {} in {:?}", msix.len(), links.len(), t.elapsed());
    apps.extend(msix);
    sort_apps(&mut apps);
    let usage = system::user_assist();
    apply_usage(&mut apps, &usage, &links);
    println!("usage entries {}, apps with last use {}", usage.len(), apps.iter().filter(|a| a.last_used.is_some()).count());
    let (code, text) = crate::platform::winget::run(&AddonContext::system(crate::availability::Availability::this_system()), &["list", "--accept-source-agreements", "--disable-interactivity"]).unwrap();
    let rows = parse_winget_table(&text);
    match_winget(&mut apps, &rows);
    println!("winget code {code} rows {} matched {} updates {}", rows.len(), apps.iter().filter(|a| !a.winget_id.is_empty()).count(), apps.iter().filter(|a| a.has_update()).count());
    let unmatched: Vec<&WingetRow> = rows.iter().filter(|r| !r.available.is_empty() && !apps.iter().any(|a| a.winget_id == r.id)).collect();
    println!("unmatched with update: {unmatched:#?}");
    if let Ok(dump) = std::env::var("APPS_DUMP") {
        let all: Vec<String> = apps.iter().filter_map(|a| a.folder()).collect();
        for a in apps.iter_mut() {
            if let Some(d) = a.folder() {
                a.size_measured = Some(folder_size(std::path::Path::new(&d), &nested_folders(&d, &all)));
            }
        }
        let rows: Vec<serde_json::Value> = apps
            .iter()
            .map(|a| {
                serde_json::json!({
                    "name": a.name, "publisher": a.publisher, "version": a.version, "available": a.available,
                    "installed": a.installed, "last_used": a.last_used.map(ymd), "size": a.size(),
                    "measured": a.size_measured.is_some(), "scope": a.scope_label(), "source": a.source.english_label(),
                    "winget": a.winget_id, "folder": a.folder(), "modify": a.can_modify(), "repair": a.can_repair(),
                    "blocker": a.uninstall_blocker(),
                })
            })
            .collect();
        std::fs::write(dump, serde_json::to_string_pretty(&rows).unwrap()).unwrap();
    }
    let no_folder = apps.iter().filter(|a| a.folder().is_none()).count();
    println!("without a folder: {no_folder}");
    for a in apps.iter().take(400) {
        println!("{:<55} | {:<8} | {:<14} | {:<10} | used {:<10} | {} | {}", a.name.chars().take(55).collect::<String>(), a.source.english_label(), a.version.chars().take(14).collect::<String>(), a.installed, a.last_used.map(ymd).unwrap_or_default(), a.available, a.folder().unwrap_or_default());
    }
}
