//! Fluidez da interface com 2 milhões de entradas (critério da Fase 2).
//! Índice sintético em memória; mede o que a interface pede a cada gesto.
//!
//! cargo test --release -p ida-core --test fluidez -- --ignored --nocapture

use std::time::{Duration, Instant};

use ida_core::tree::Tree;
use ida_core::view::{self, Cache, Filter, Kind, Order};
use ida_index::{flags, EntryMeta, Index, IndexBuilder};

/// 50 pastas × 400 subpastas × 90 arquivos, mais uma pasta com 150 mil
/// arquivos: 1 970 052 entradas.
fn indice() -> (Index, u32) {
    let mut b = IndexBuilder::new(0, "C:").with_capacity(2_000_000);
    let mut key = 1u64;
    let mut push = |b: &mut IndexBuilder, parent: u64, name: &str, dir: bool, size: u64| {
        let k = key;
        key += 1;
        b.push(
            name,
            EntryMeta {
                key: k,
                parent_key: parent,
                flags: if dir { flags::DIR } else { 0 },
                logical: size,
                allocated: size,
                ..Default::default()
            },
        );
        k
    };
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for a in 0..50 {
        let da = push(&mut b, 0, &format!("Pasta {a}"), true, 0);
        for s in 0..400 {
            let ds = push(&mut b, da, &format!("sub{s}"), true, 0);
            for f in 0..90 {
                let ext = ["dll", "pak", "txt", "jpg", "exe"][f % 5];
                push(
                    &mut b,
                    ds,
                    &format!("arquivo{f}.{ext}"),
                    false,
                    rnd() % 50_000_000,
                );
            }
        }
    }
    let grande = push(&mut b, 0, "Muitos arquivos", true, 0);
    for f in 0..150_000 {
        push(
            &mut b,
            grande,
            &format!("item{f:06}.bin"),
            false,
            rnd() % 1_000_000,
        );
    }
    let idx = b.finish();
    let g = idx.lookup(["Muitos arquivos"]).unwrap();
    (idx, g)
}

fn medir<R>(nome: &str, f: impl FnOnce() -> R) -> (R, Duration) {
    let t = Instant::now();
    let r = f();
    let d = t.elapsed();
    println!("{nome:<48} {:>8.1} ms", d.as_secs_f64() * 1e3);
    (r, d)
}

#[test]
#[ignore = "medição: rodar em release"]
fn dois_milhoes() {
    let ((idx, grande), _) = medir("construir o índice", indice);
    println!("entradas: {}", idx.len());
    assert!(idx.len() > 1_900_000);
    let mut c = Cache::default();

    medir("filhos da raiz (1ª página)", || {
        view::children_cached(&idx, &mut c, 0, Order::Allocated, 0, 200)
    });
    let (_, frio) = medir("pasta de 150 mil: 1ª página (ordena)", || {
        view::children_cached(&idx, &mut c, grande, Order::Allocated, 0, 200)
    });
    let (p, rolar) = medir("pasta de 150 mil: página no meio (cache)", || {
        view::children_cached(&idx, &mut c, grande, Order::Allocated, 75_000, 200)
    });
    assert_eq!(p.unwrap().items.len(), 200);
    medir("pasta de 150 mil: por nome (ordena)", || {
        view::children_cached(&idx, &mut c, grande, Order::Name, 0, 200)
    });
    let filho = idx.lookup(["Muitos arquivos", "item074999.bin"]).unwrap();
    medir("posição de um filho (cache)", || {
        view::position(&idx, &mut c, grande, Order::Name, filho)
    });
    let (_, mapa) = medir("treemap da raiz 1200×800", || {
        view::treemap(&idx, 0, 1200.0, 800.0)
    });
    medir("treemap da pasta de 150 mil", || {
        view::treemap(&idx, grande, 1200.0, 800.0)
    });
    let texto = |text| Filter {
        text,
        kind: Kind::All,
        min_allocated: 0,
    };
    let (r, busca) = medir("busca \"dll\" no índice inteiro", || {
        view::search(&idx, 0, texto("dll"), view::MAX_RESULTS)
    });
    println!("  encontrados: {}", r.unwrap().matches);
    medir("busca \"ação\" (não ASCII) no índice inteiro", || {
        view::search(&idx, 0, texto("ação"), view::MAX_RESULTS)
    });
    let pasta = idx.lookup(["Pasta 7"]).unwrap();
    medir("busca \"pak\" numa pasta (36 mil itens)", || {
        view::search(&idx, pasta, texto("pak"), view::MAX_RESULTS)
    });
    let maiores = Filter {
        text: "",
        kind: Kind::Files,
        min_allocated: 40_000_000,
    };
    medir("arquivos ≥ 40 MB no índice inteiro", || {
        view::search(&idx, 0, maiores, view::MAX_RESULTS)
    });

    let mut arvore = Tree::new(&idx, 0, Order::Allocated).unwrap();
    let (_, abrir_grande) = medir("árvore: abrir a pasta de 150 mil", || {
        arvore.set_expanded(&idx, grande, true)
    });
    let (linhas, _) = medir("árvore: 200 linhas no meio", || {
        arvore.rows(80_000, 200).len()
    });
    assert_eq!(linhas, 200);
    let p7 = idx.lookup(["Pasta 7"]).unwrap();
    let (_, abrir_outra) = medir("árvore: abrir outra pasta com a grande aberta", || {
        arvore.set_expanded(&idx, p7, true)
    });
    medir("árvore: posição de uma linha", || arvore.position(p7));
    println!("  linhas visíveis: {}", arvore.len());
    assert!(
        abrir_grande < Duration::from_millis(100),
        "abrir: {abrir_grande:?}"
    );
    assert!(
        abrir_outra < Duration::from_millis(100),
        "abrir outra: {abrir_outra:?}"
    );

    // Classificação (Fase 3, etapa 1): alegações esparsas e o veredito de
    // cada item herdado do ancestral mais próximo.
    let ctx = ida_classify::builtin::Context {
        volume_root: true,
        system_volume: true,
        current_user: None,
    };
    let (cl, classificar) = medir("classificar (proteções embutidas)", || {
        let mut claims = ida_classify::builtin::claims(&idx, &ctx);
        for (i, nome) in ["Pasta 3", "Pasta 7", "Muitos arquivos"].iter().enumerate() {
            let n = idx.lookup([*nome]).unwrap();
            claims.push(ida_classify::Claim {
                node: n,
                scope: ida_classify::Scope::Subtree,
                category: ida_classify::Category::Game,
                safety: [
                    ida_classify::Safety::Protected,
                    ida_classify::Safety::Review,
                ][i % 2],
                owner: None,
                evidence: ida_classify::Evidence {
                    layer: ida_classify::Layer::Provider,
                    confidence: ida_classify::Confidence::High,
                    what: "teste".into(),
                    source: "teste".into(),
                },
            });
        }
        ida_classify::classify(&idx, claims)
    });
    let (_, um) = medir("veredito de 200 linhas", || {
        (0..200u32)
            .filter(|i| cl.verdict(&idx, 1_000_000 + i).safety != ida_classify::Safety::Movable)
            .count()
    });
    let (protegidos, todos) = medir("veredito de todos os itens", || {
        (0..idx.len() as u32)
            .filter(|&i| cl.verdict(&idx, i).safety == ida_classify::Safety::Protected)
            .count()
    });
    println!("  protegidos: {protegidos}");
    // Etapa 7: categoria de cada item (filtro da busca) e resumo do Painel.
    let (cats, categorias) = medir("categoria de todos os itens", || cl.categories(&idx));
    let (resumo, resumir) = medir("espaço por categoria e blocos", || cl.breakdown(&idx));
    println!("  blocos: {}", resumo.blocks.len());
    assert_eq!(cats.len(), idx.len());
    assert!(
        categorias < Duration::from_millis(500),
        "categorias: {categorias:?}"
    );
    assert!(resumir < Duration::from_millis(500), "resumo: {resumir:?}");
    assert!(
        classificar < Duration::from_millis(2_000),
        "classificar: {classificar:?}"
    );
    assert!(um < Duration::from_millis(16), "200 linhas: {um:?}");
    let _ = todos;

    // Etapa 5: assinaturas de motor no índice inteiro (uma vez por análise).
    let (achados, motores) = medir("assinaturas de motor no índice inteiro", || {
        ida_identify::engines::detect(&idx).len()
    });
    println!("  assinaturas: {achados}");
    assert!(
        motores < Duration::from_millis(2_000),
        "motores: {motores:?}"
    );

    // Rolar precisa caber num quadro; o resto, num gesto (< 100 ms em release).
    assert!(rolar < Duration::from_millis(16), "rolar: {rolar:?}");
    assert!(frio < Duration::from_millis(100), "abrir pasta: {frio:?}");
    assert!(mapa < Duration::from_millis(100), "treemap: {mapa:?}");
    assert!(busca < Duration::from_millis(500), "busca: {busca:?}");
}
