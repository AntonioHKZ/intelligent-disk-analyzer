use super::*;
use crate::{Memory, Value};

fn t(s: &str) -> Value {
    Value::Text(s.into())
}

fn acf(id: &str, name: &str, dir: &str, size: u64) -> String {
    format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{dir}\"\n\t\"SizeOnDisk\"\t\t\"{size}\"\n\t\"LastPlayed\"\t\t\"1765000000\"\n}}\n"
    )
}

fn steam_machine() -> Memory {
    Memory::new()
        .key(Hive::CurrentUser, View::Native, r"Software\Valve\Steam", &[("SteamPath", t("d:/steam"))])
        .file(
            r"D:\steam\steamapps\libraryfolders.vdf",
            "\"libraryfolders\"\n{\n\"0\" { \"path\" \"D:\\\\steam\" }\n\"1\" { \"path\" \"C:\\\\SteamLibrary\" }\n}\n",
        )
        .file(r"D:\steam\steamapps\appmanifest_228980.acf", acf("228980", "Steamworks Common Redistributables", "Steamworks Shared", 10))
        .file(r"D:\steam\steamapps\appmanifest_10.acf", acf("10", "Jogo Um", "Jogo Um", 5_000))
        .file(r"C:\SteamLibrary\steamapps\appmanifest_20.acf", acf("20", "Jogo Dois", "JogoDois", 7_000))
        .file(r"C:\SteamLibrary\steamapps\appmanifest_30.acf", acf("30", "Malicioso", r"..\\..\\Windows", 1))
        .file(r"C:\SteamLibrary\steamapps\appmanifest_40.acf", "\"AppState\" { \"appid\" ")
}

#[test]
fn steam_outside_the_default_path_with_two_libraries() {
    let f = find(&steam_machine());
    let names: Vec<&str> = f.games.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(
        names,
        ["Jogo Um", "Steamworks Common Redistributables", "Jogo Dois"]
    );
    let um = &f.games[0];
    assert_eq!(
        um.location,
        PathBuf::from(r"D:\steam\steamapps\common\Jogo Um")
    );
    assert_eq!(
        (um.declared_size, um.last_played, um.kind),
        (Some(5_000), Some(1_765_000_000), Kind::Game)
    );
    assert_eq!(f.games[1].kind, Kind::Shared);
    assert_eq!(
        f.games[2].location,
        PathBuf::from(r"C:\SteamLibrary\steamapps\common\JogoDois")
    );
    assert_eq!(f.libraries.len(), 2);
    // installdir com caminho e manifesto truncado viram problema, não jogo.
    assert_eq!(f.problems.len(), 2, "{:?}", f.problems);
    let p = f
        .parts
        .iter()
        .find(|p| p.game == "Jogo Dois" && p.cache)
        .unwrap();
    assert_eq!(
        p.location,
        PathBuf::from(r"C:\SteamLibrary\steamapps\shadercache\20")
    );
}

#[test]
fn epic_manifests() {
    let item = |name: &str, loc: &str, cats: &str, incomplete: bool| {
        format!(
            r#"{{"DisplayName":"{name}","AppName":"{name}X","InstallLocation":"{loc}","InstallSize":123,"AppCategories":[{cats}],"bIsIncompleteInstall":{incomplete}}}"#
        )
    };
    let m = Memory::new()
        .var("ProgramData", r"C:\ProgramData")
        .file(
            r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests\A.item",
            item(
                "Jogo Epic",
                r"D:\\Epic\\JogoEpic",
                r#""public","games""#,
                false,
            ),
        )
        .file(
            r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests\B.item",
            item(
                "Unreal Engine",
                r"C:\\Epic\\UE_5",
                r#""public","applications""#,
                false,
            ),
        )
        .file(
            r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests\C.item",
            item("Baixando", r"D:\\Epic\\Meio", r#""games""#, true),
        )
        .file(
            r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests\D.item",
            "{ quebrado",
        );
    let f = find(&m);
    assert_eq!(f.games.len(), 2);
    assert_eq!(f.games[0].name, "Jogo Epic");
    assert_eq!(f.games[0].location, PathBuf::from(r"D:\Epic\JogoEpic"));
    assert_eq!(f.games[0].declared_size, Some(123));
    assert_eq!(f.games[1].kind, Kind::App);
    assert_eq!(f.problems.len(), 1);
}

#[test]
fn gog_registry_without_dlc() {
    let base = r"SOFTWARE\GOG.com\Games";
    let m = Memory::new()
        .key(
            Hive::LocalMachine,
            View::Bits32,
            &format!(r"{base}\1207658924"),
            &[
                ("gameName", t("Jogo GOG")),
                ("path", t(r"D:\GOG Games\Jogo GOG")),
            ],
        )
        .key(
            Hive::LocalMachine,
            View::Bits32,
            &format!(r"{base}\1207658925"),
            &[
                ("gameName", t("DLC")),
                ("path", t(r"D:\GOG Games\Jogo GOG")),
                ("dependsOn", t("1207658924")),
            ],
        )
        .key(
            Hive::LocalMachine,
            View::Bits32,
            &format!(r"{base}\3"),
            &[("gameName", t("Sem pasta"))],
        );
    let f = find(&m);
    assert_eq!(f.games.len(), 1);
    assert_eq!(
        (f.games[0].name.as_str(), f.games[0].launcher),
        ("Jogo GOG", Launcher::Gog)
    );
}

#[test]
fn xbox_gaming_root_and_packages() {
    let mut root = b"RGBX\x01\x00\x00\x00".to_vec();
    for u in "XboxGames".encode_utf16().chain([0]) {
        root.extend(u.to_le_bytes());
    }
    let m = Memory::new()
        .file(r"D:\.GamingRoot", root)
        .file(r"D:\XboxGames\Forza\Content\game.exe", "x")
        .file(r"D:\XboxGames\Outro\Content\a.exe", "x")
        .key(
            Hive::CurrentUser,
            View::Native,
            &format!(
                r"{}\Microsoft.ForzaHorizon5_1.0_x64__8wekyb3d8bbwe",
                crate::programs::PACKAGES_KEY
            ),
            &[
                ("DisplayName", t("Forza Horizon 5")),
                ("PackageRootFolder", t(r"D:\XboxGames\Forza\Content")),
            ],
        );
    let f = find(&m);
    assert_eq!(f.libraries.len(), 1);
    let names: Vec<&str> = f.games.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Forza Horizon 5", "Outro"]);
    assert_eq!(f.games[0].location, PathBuf::from(r"D:\XboxGames\Forza"));
}

#[test]
fn gaming_root_parser_refuses_garbage() {
    assert_eq!(parse_gaming_root(b"XXXX\x01\x00\x00\x00"), None);
    assert_eq!(parse_gaming_root(b"RGB"), None);
    let mut b = b"RGBX\x01\x00\x00\x00".to_vec();
    for s in ["..\\Windows", "C:\\Fora", "Jogos"] {
        for u in s.encode_utf16().chain([0]) {
            b.extend(u.to_le_bytes());
        }
    }
    assert_eq!(parse_gaming_root(&b), Some(vec!["Jogos".to_owned()]));
}

#[test]
fn nothing_installed_finds_nothing() {
    assert_eq!(find(&Memory::new()), Found::default());
}

fn riot_machine() -> Memory {
    let yaml = |path: &str, shortcut: &str| {
        format!(
            "auto_patching_enabled_by_player: true\ndependencies:\n    vanguard: true\nproduct_install_full_path: \"{path}\"\nproduct_install_root: \"C:/Riot Games\"\nshortcut_name: \"{shortcut}\"\n"
        )
    };
    let m = r"C:\ProgramData\Riot Games\Metadata";
    Memory::new()
        .var("ProgramData", r"C:\ProgramData")
        .file(&format!(r"{m}\valorant.live\valorant.live.product_settings.yaml"), yaml("C:/Riot Games/VALORANT/live", "VALORANT.lnk"))
        .file(&format!(r"{m}\league_of_legends.live\league_of_legends.live.product_settings.yaml"), yaml("C:/Riot Games/League of Legends", ""))
        .file(
            &format!(r"{m}\league_of_legends.live.game_patch\league_of_legends.live.game_patch.product_settings.yaml"),
            yaml("C:/Riot Games/League of Legends", "duplicado"),
        )
        .file(&format!(r"{m}\Riot Client\Riot Client.product_settings.yaml"), yaml("C:/Riot Games/Riot Client", ""))
        .key(
            Hive::LocalMachine,
            View::Native,
            &format!(r"{}\Riot Game valorant.live", crate::programs::UNINSTALL_KEY),
            &[
                ("DisplayName", t("VALORANT")),
                ("Publisher", t("Riot Games, Inc")),
                ("InstallLocation", t("C:/Riot Games/VALORANT/live")),
            ],
        )
}

#[test]
fn riot_metadata() {
    let f = find(&riot_machine());
    let names: Vec<(&str, Kind)> = f.games.iter().map(|g| (g.name.as_str(), g.kind)).collect();
    assert_eq!(
        names,
        [
            ("Riot Client", Kind::App),
            ("League of Legends", Kind::Game),
            ("VALORANT", Kind::Game)
        ]
    );
    let v = f.games.iter().find(|g| g.name == "VALORANT").unwrap();
    assert_eq!(
        v.location,
        PathBuf::from(r"C:\Riot Games\VALORANT"),
        "sobe da pasta live"
    );
    assert_eq!(f.libraries[0].location, PathBuf::from(r"C:\Riot Games"));
    assert_eq!(
        yaml_top("a: \"b\"\n  c: d\n- e\nf:g:h\n"),
        [("a".into(), "b".into()), ("f".into(), "g:h".into())]
    );
}

#[test]
fn medium_confidence_launchers() {
    let u = crate::programs::UNINSTALL_KEY;
    let m = Memory::new()
        .var("APPDATA", r"C:\Users\Ana\AppData\Roaming")
        .key(Hive::LocalMachine, View::Bits32, r"SOFTWARE\Ubisoft\Launcher\Installs\635", &[("InstallDir", t("D:/Ubisoft/Jogo U/"))])
        .key(Hive::LocalMachine, View::Bits32, &format!(r"{u}\Uplay Install 635"), &[("DisplayName", t("Jogo Ubisoft"))])
        .key(Hive::LocalMachine, View::Bits32, r"SOFTWARE\EA Games\Jogo EA", &[("Install Dir", t(r"D:\EA\Jogo EA\"))])
        .key(Hive::LocalMachine, View::Bits32, &format!(r"{u}\Diablo"), &[
            ("DisplayName", t("Diablo IV")),
            ("Publisher", t("Blizzard Entertainment")),
            ("InstallLocation", t(r"D:\Blizzard\Diablo IV")),
        ])
        .key(Hive::LocalMachine, View::Bits32, &format!(r"{u}\BNet"), &[
            ("DisplayName", t("Battle.net")),
            ("Publisher", t("Blizzard Entertainment")),
            ("InstallLocation", t(r"C:\Program Files (x86)\Battle.net")),
        ])
        .key(Hive::CurrentUser, View::Native, &format!(r"{u}\AmazonGames/Jogo A"), &[
            ("DisplayName", t("Jogo Amazon")),
            ("InstallLocation", t(r"D:\Amazon Games\Library\Jogo A")),
            ("UninstallString", t(r#""C:\Users\Ana\AppData\Local\Amazon Games\App\Amazon Game Remover.exe" -m Game -p x"#)),
        ])
        .file(r"C:\Users\Ana\AppData\Roaming\itch\apps\jogo-indie\jogo.exe", "x")
        .key(Hive::LocalMachine, View::Bits32, &format!(r"{u}\Jogo GOG_is1"), &[
            ("DisplayName", t("Jogo GOG Offline")),
            ("Publisher", t("GOG.com")),
            ("InstallLocation", t(r"D:\GOG Games\Jogo")),
        ])
        .key(Hive::LocalMachine, View::Bits32, &format!(r"{u}\GalaxyClient"), &[
            ("DisplayName", t("GOG GALAXY")),
            ("Publisher", t("GOG.com")),
            ("InstallLocation", t(r"C:\Program Files (x86)\GOG Galaxy")),
        ]);
    let f = find(&m);
    let got: Vec<(Launcher, &str, Kind, ida_classify::Confidence)> = f
        .games
        .iter()
        .map(|g| (g.launcher, g.name.as_str(), g.kind, g.confidence))
        .collect();
    use ida_classify::Confidence::Medium;
    assert_eq!(
        got,
        [
            (Launcher::Ubisoft, "Jogo Ubisoft", Kind::Game, Medium),
            (Launcher::Ea, "Jogo EA", Kind::Game, Medium),
            (Launcher::BattleNet, "Battle.net", Kind::App, Medium),
            (Launcher::BattleNet, "Diablo IV", Kind::Game, Medium),
            (Launcher::Gog, "Jogo GOG Offline", Kind::Game, Medium),
            (Launcher::Amazon, "Jogo Amazon", Kind::Game, Medium),
            (Launcher::Itch, "jogo-indie", Kind::Game, Medium),
        ]
    );
    assert_eq!(f.games[0].location, PathBuf::from(r"D:\Ubisoft\Jogo U"));
}

#[test]
fn epic_new_launcher_installations_log() {
    let base = r"C:\Users\ana\AppData\Local\com.epicgames.eglv2";
    let log = [
        r#"{"version":1,"writtenAt":"x","entries":5}"#,
        r#"{"installationId":"A","complete":false,"dir":"C:\\Users\\ana\\Epic Games\\JogoA","platform":"Windows","namespace":"n1","itemId":"itemA"}"#,
        r#"{"installationId":"A","complete":true,"dir":"C:\\Users\\ana\\Epic Games\\JogoA","platform":"Windows","namespace":"n1","itemId":"itemA"}"#,
        // Só incompleta: ainda baixando.
        r#"{"installationId":"B","complete":false,"dir":"C:\\Users\\ana\\Epic Games\\Baixando","platform":"Windows","namespace":"n2","itemId":"itemB"}"#,
        "isto não é json",
        // Ferramenta (namespace ue), sem .egstore e sem título no catálogo.
        r#"{"installationId":"C","complete":true,"dir":"D:\\UE_5.4","platform":"Windows","namespace":"ue","itemId":"itemC"}"#,
        // Caminho relativo: recusado.
        r#"{"installationId":"D","complete":true,"dir":"..\\fora","platform":"Windows","namespace":"n3","itemId":"itemD"}"#,
    ]
    .join("\n");
    let m = Memory::new()
        .var("LOCALAPPDATA", r"C:\Users\ana\AppData\Local")
        .file(&format!(r"{base}\installations.jsonl"), log)
        .file(
            &format!(r"{base}\cache\prod\catalog-cache.json"),
            r#"{"items":{"itemA":{"item":{"id":"itemA","title":"Jogo A"}}}}"#,
        )
        .file(r"C:\Users\ana\Epic Games\JogoA\.egstore\x.manifest", "x");
    let f = find(&m);
    let got: Vec<(&str, &str, Kind, ida_classify::Confidence)> = f
        .games
        .iter()
        .map(|g| (g.name.as_str(), g.id.as_str(), g.kind, g.confidence))
        .collect();
    assert_eq!(
        got,
        [
            (
                "Jogo A",
                "itemA",
                Kind::Game,
                ida_classify::Confidence::High
            ),
            (
                "UE_5.4",
                "itemC",
                Kind::App,
                ida_classify::Confidence::Medium
            ),
        ]
    );
    assert_eq!(
        f.games[0].location,
        PathBuf::from(r"C:\Users\ana\Epic Games\JogoA")
    );
    assert!(f.games.iter().all(|g| g.declared_size.is_none()));
    assert_eq!(
        f.problems.len(),
        1,
        "a linha quebrada vira problema, não pânico"
    );
}
