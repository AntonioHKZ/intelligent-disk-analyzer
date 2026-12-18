use ida_classify::builtin::Context;
use ida_index::{flags, EntryMeta, IndexBuilder};

use super::*;

const HEAD: &str = "formato = 1\nversao = 3\nnome = \"teste\"\ndata = \"2026-12-13\"\n";

fn one(rule: &str) -> Result<Pack, String> {
    parse(&format!("{HEAD}[[regra]]\n{rule}"))
}

const BASE: &str = "id = \"x\"\nonde = \"nome\"\nnome = \"pasta\"\ncategoria = \"cache\"\nseguranca = \"revisar\"\ntexto = \"t\"\n";

#[test]
fn embedded_pack_is_valid() {
    let p = parse(include_str!("../regras/embutidas.toml")).expect("pacote embutido");
    assert!(p.rules.len() >= 30);
    assert_eq!(embedded().rules.len(), p.rules.len());
}

#[test]
fn bad_packs_are_refused_whole() {
    assert!(one(BASE).is_ok());
    for bad in [
        BASE.replace("revisar", "pode-mover"),
        BASE.replace("\"cache\"", "\"lixo\""),
        BASE.replace("onde = \"nome\"", "onde = \"lugar\""),
        BASE.replace("nome = \"pasta\"", "nome = \"..\""),
        BASE.replace("nome = \"pasta\"", "nome = \"a\\\\b\""),
        BASE.replace("texto = \"t\"", "texto = \"\""),
        "id = \"x\"\nonde = \"sistema\"\ncaminho = 'Windows\\..\\Users'\ncategoria = \"cache\"\nseguranca = \"revisar\"\ntexto = \"t\"\n".into(),
        BASE.replace("id = \"x\"\n", ""),
    ] {
        assert!(one(&bad).is_err(), "{bad}");
    }
    let dup = format!("{HEAD}[[regra]]\n{BASE}[[regra]]\n{BASE}");
    assert!(parse(&dup).is_err(), "id repetido");
    assert!(parse("formato = 2\nversao = 1\nnome = \"x\"\ndata = \"d\"").is_err());
    assert!(
        parse(&HEAD.replace("versao = 3\n", "")).is_err(),
        "sem versão"
    );
    assert!(parse(&HEAD.replace("versao = 3", "versao = 0")).is_err());
    assert!(parse(&HEAD.replace("versao = 3", "versao = -1")).is_err());
    assert_eq!(parse(HEAD).unwrap().version, 3);
    assert!(parse("isto não é toml [").is_err());
    assert!(parse(&"a".repeat(MAX_BYTES + 1)).is_err());
    assert!(one(&format!("{BASE}fora_de = [\"a\\\\b\"]\n")).is_err());
    assert!(one(&format!("{BASE}fora_de = \"x\"\n")).is_err());
    assert_eq!(
        one(&format!("{BASE}fora_de = [\"AppData\"]\n"))
            .unwrap()
            .rules[0]
            .outside,
        ["AppData"]
    );
}

fn index() -> Index {
    let mut b = IndexBuilder::new(0, "C:");
    for (key, parent, name, dir) in [
        (1, 0, "Windows", true),
        (2, 1, "WinSxS", true),
        (3, 0, "Users", true),
        (4, 3, "Ana", true),
        (5, 4, "AppData", true),
        (6, 5, "Local", true),
        (7, 6, "npm-cache", true),
        (10, 4, "projeto", true),
        (11, 10, "package.json", false),
        (12, 10, "node_modules", true),
        (13, 12, "dep", true),
        (14, 13, "node_modules", true),
        (20, 4, "sem-pacote", true),
        (21, 20, "node_modules", true),
        (30, 4, "rust", true),
        (31, 30, "Cargo.toml", false),
        (32, 30, "target", true),
        (40, 4, "target", true),
        // Programa instalado: o node_modules dele não é de um projeto.
        (50, 6, "Programs", true),
        (51, 50, "Editor", true),
        (52, 51, "resources", true),
        (53, 52, "app", true),
        (54, 53, "package.json", false),
        (55, 53, "node_modules", true),
    ] {
        b.push(
            name,
            EntryMeta {
                key,
                parent_key: parent,
                flags: if dir { flags::DIR } else { 0 },
                ..Default::default()
            },
        );
    }
    b.finish()
}

#[test]
fn rules_match_with_their_proofs() {
    let idx = index();
    let ctx = Context {
        volume_root: true,
        system_volume: true,
        current_user: Some("Ana".into()),
    };
    let mut got: Vec<String> = claims(&idx, &ctx, &embedded())
        .iter()
        .map(|c| idx.path(c.node, '\\'))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            r"C:\Users\Ana\AppData\Local\npm-cache",
            r"C:\Users\Ana\projeto\node_modules",
            r"C:\Users\Ana\rust\target",
            r"C:\Windows\WinSxS",
        ],
        "node_modules sem package.json, target sem Cargo.toml e o node_modules interno ficam de fora"
    );
    let w = claims(&idx, &ctx, &embedded())
        .into_iter()
        .find(|c| idx.name(c.node) == "WinSxS")
        .unwrap();
    assert!(w.evidence.what.contains("Grande, mas esperado"));
    assert!(w.evidence.source.contains("windows-winsxs"));
    // Outra unidade: só as regras de nome valem.
    let outra = Context {
        system_volume: false,
        ..ctx
    };
    assert_eq!(claims(&idx, &outra, &embedded()).len(), 2);
}

mod assinatura {
    use super::super::sign::*;
    use super::HEAD;

    const SEED: [u8; 32] = [7; 32];

    fn signed(text: &str) -> (Vec<u8>, Manifest) {
        let bytes = text.as_bytes().to_vec();
        let p = crate::parse(text).unwrap();
        let m = Manifest {
            version: p.version,
            file: file_name(p.version),
            size: bytes.len(),
            signature: sign(&SEED, &bytes),
        };
        (bytes, m)
    }

    #[test]
    fn only_untouched_packs_with_the_right_key_pass() {
        let key = public_of(&SEED);
        let (bytes, m) = signed(HEAD);
        assert_eq!(verify_with(&key, &bytes, &m.signature).unwrap().version, 3);
        // Um byte trocado, outra chave, a assinatura de outro pacote: recusados.
        let mut torto = bytes.clone();
        torto[0] ^= 1;
        assert!(verify_with(&key, &torto, &m.signature).is_err());
        assert!(verify_with(&public_of(&[8; 32]), &bytes, &m.signature).is_err());
        let outro = signed(&HEAD.replace("teste", "outro")).1.signature;
        assert!(verify_with(&key, &bytes, &outro).is_err());
        // Sem o contexto, a mesma chave não confere (assinatura de outro uso).
        let crua =
            ed25519_dalek::Signer::sign(&ed25519_dalek::SigningKey::from_bytes(&SEED), &bytes);
        assert!(verify_with(&key, &bytes, &crua.to_bytes()).is_err());
        // A chave embutida não é a de teste.
        assert!(verify(&bytes, &m.signature).is_err());
    }

    #[test]
    fn a_signed_pack_still_cannot_loosen() {
        let text = format!(
            "{HEAD}[[regra]]\nid = \"x\"\nonde = \"nome\"\nnome = \"a\"\ncategoria = \"cache\"\nseguranca = \"pode-mover\"\ntexto = \"t\"\n"
        );
        let bytes = text.as_bytes();
        let sig = sign(&SEED, bytes);
        assert!(verify_with(&public_of(&SEED), bytes, &sig).is_err());
    }

    #[test]
    fn manifest_round_trip_and_refusals() {
        let (bytes, m) = signed(HEAD);
        let json = manifest_json(&m);
        assert_eq!(parse_manifest(json.as_bytes()).unwrap(), m);
        let bom = [b"\xEF\xBB\xBF".as_slice(), json.as_bytes()].concat();
        assert_eq!(parse_manifest(&bom).unwrap(), m);
        let key = public_of(&SEED);
        assert!(check_download(&key, &m, &bytes).is_ok());
        for bad in [
            json.replace("regras-3.toml", "https://outro.site/regras-3.toml"),
            json.replace("regras-3.toml", "regras-4.toml"),
            json.replace("regras-3.toml", "..\\\\regras-3.toml"),
            json.replace("\"formato\": 1", "\"formato\": 2"),
            json.replace("\"versao\": 3", "\"versao\": 0"),
            json.replace(&format!("\"tamanho\": {}", m.size), "\"tamanho\": 99999999"),
            json.replace(&to_hex(&m.signature), "abc"),
            "[]".into(),
            "{".into(),
        ] {
            assert!(parse_manifest(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(parse_manifest(&vec![b' '; MAX_MANIFEST + 1]).is_err());
        // Pacote certo, anúncio errado: versão ou tamanho diferentes.
        let mut v = m.clone();
        v.version = 4;
        assert!(check_download(&key, &v, &bytes).is_err());
        let mut t = m.clone();
        t.size += 1;
        assert!(check_download(&key, &t, &bytes).is_err());
    }

    #[test]
    fn hex() {
        assert_eq!(to_hex(&[0, 0xab, 0x10]), "00ab10");
        assert_eq!(from_hex::<3>("00AB10"), Some([0, 0xab, 0x10]));
        assert_eq!(from_hex::<3>("00ab1"), None);
        assert_eq!(from_hex::<2>("zz00"), None);
        assert_eq!(from_hex::<1>("é"), None);
    }

    #[test]
    fn active_pack_starts_embedded() {
        assert_eq!(crate::active().version, crate::embedded().version);
        assert!(crate::embedded().version >= 1);
    }
}

#[test]
fn expected_ranges_become_numbers_only_when_exact() {
    let r = |e: &str| Rule {
        expected: Some(e.into()),
        ..one(BASE).unwrap().rules[0].clone()
    };
    assert_eq!(r("5 a 15 GB").expected_max(), Some(15_000_000_000));
    assert_eq!(r("200 a 800 MB").expected_max(), Some(800_000_000));
    assert_eq!(r("1,5 a 2,5 GB").expected_max(), Some(2_500_000_000));
    for vago in [
        "até alguns GB",
        "2 a 10 GB por emulador",
        "15 a 5 GB",
        "5 a 15 TB",
        "x a y GB",
        "",
    ] {
        assert_eq!(r(vago).expected_max(), None, "{vago}");
    }
    // As faixas do pacote embutido que são intervalos simples viram número.
    let com_numero = embedded()
        .rules
        .iter()
        .filter(|r| r.expected_max().is_some())
        .count();
    assert!(com_numero >= 6, "{com_numero}");
}
