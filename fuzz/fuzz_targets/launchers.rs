//! Os mesmos bytes como manifesto do Steam, da Epic (clássico e `installations.jsonl`), da Riot e
//! `.GamingRoot` do Xbox: os provedores devolvem jogos ou problemas, nunca pânico, e nenhum
//! jogo aponta para fora de uma pasta local absoluta.
#![no_main]

use ida_identify::games::{find, parse_gaming_root};
use ida_identify::{Hive, Memory, Value, View};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = parse_gaming_root(data);
    let m = Memory::new()
        .var("ProgramData", r"C:\ProgramData")
        .var("LOCALAPPDATA", r"C:\Users\a\AppData\Local")
        .file(r"C:\Users\a\AppData\Local\com.epicgames.eglv2\installations.jsonl", data.to_vec())
        .file(r"C:\Users\a\AppData\Local\com.epicgames.eglv2\cache\prod\catalog-cache.json", data.to_vec())
        .key(Hive::CurrentUser, View::Native, r"Software\Valve\Steam", &[("SteamPath", Value::Text("c:/steam".into()))])
        .file(r"C:\steam\steamapps\libraryfolders.vdf", data.to_vec())
        .file(r"C:\steam\steamapps\appmanifest_1.acf", data.to_vec())
        .file(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests\a.item", data.to_vec())
        .file(r"D:\.GamingRoot", data.to_vec())
        .file(
            r"C:\ProgramData\Riot Games\Metadata\jogo.live\jogo.live.product_settings.yaml",
            data.to_vec(),
        );
    let f = find(&m);
    for g in &f.games {
        let s = g.location.to_string_lossy();
        let b = s.as_bytes();
        assert!(b.len() >= 3 && b[1] == b':' && b[2] == b'\\', "{s}");
        assert!(!s.split('\\').any(|p| p == ".."), "{s}");
    }
});
