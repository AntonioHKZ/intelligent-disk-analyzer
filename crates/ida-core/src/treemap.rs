//! Treemap "squarified" (Bruls, Huizing e van Wijk, 2000), calculado no núcleo
//! para que a interface só desenhe retângulos (ADR 0001 e 0012).

/// Retângulo em pixels (ou qualquer unidade), com o item que representa.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Tamanho que o retângulo representa.
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Pior proporção (lado maior / lado menor) de uma linha com estas áreas,
/// dispostas ao longo de um lado de comprimento `side`.
fn worst(row: &[f64], side: f64) -> f64 {
    let sum: f64 = row.iter().sum();
    if sum <= 0.0 || side <= 0.0 {
        return f64::INFINITY;
    }
    let (min, max) = row.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), &a| {
        (lo.min(a), hi.max(a))
    });
    let s2 = side * side;
    let sum2 = sum * sum;
    (s2 * max / sum2).max(sum2 / (s2 * min))
}

/// Dispõe `items` (id, tamanho), já em ordem decrescente de tamanho, dentro de
/// `area`. Itens de tamanho zero ficam de fora. A soma das áreas dos
/// retângulos é a área de `area`, proporcional aos tamanhos.
pub fn squarify(items: &[(u32, u64)], area: Rect) -> Vec<Tile> {
    let total: f64 = items.iter().map(|&(_, s)| s as f64).sum();
    let mut out = Vec::with_capacity(items.len());
    if total <= 0.0 || area.w <= 0.0 || area.h <= 0.0 {
        return out;
    }
    let scale = area.w * area.h / total;
    let sized: Vec<(u32, f64, u64)> = items
        .iter()
        .filter(|&&(_, s)| s > 0)
        .map(|&(id, s)| (id, s as f64 * scale, s))
        .collect();
    let mut free = area;
    let mut i = 0;
    while i < sized.len() {
        let side = free.w.min(free.h);
        // Cresce a linha enquanto a pior proporção não piorar.
        let mut end = i + 1;
        let mut row: Vec<f64> = vec![sized[i].1];
        while end < sized.len() {
            let mut next = row.clone();
            next.push(sized[end].1);
            if worst(&next, side) > worst(&row, side) {
                break;
            }
            row = next;
            end += 1;
        }
        let row_area: f64 = row.iter().sum();
        // A linha ocupa uma faixa ao longo do lado menor do espaço livre.
        if free.w >= free.h {
            let strip = row_area / free.h;
            let mut y = free.y;
            for (k, &a) in row.iter().enumerate() {
                let h = a / strip;
                out.push(Tile {
                    id: sized[i + k].0,
                    x: free.x,
                    y,
                    w: strip,
                    h,
                    size: sized[i + k].2,
                });
                y += h;
            }
            free = Rect {
                x: free.x + strip,
                w: (free.w - strip).max(0.0),
                ..free
            };
        } else {
            let strip = row_area / free.w;
            let mut x = free.x;
            for (k, &a) in row.iter().enumerate() {
                let w = a / strip;
                out.push(Tile {
                    id: sized[i + k].0,
                    x,
                    y: free.y,
                    w,
                    h: strip,
                    size: sized[i + k].2,
                });
                x += w;
            }
            free = Rect {
                y: free.y + strip,
                h: (free.h - strip).max(0.0),
                ..free
            };
        }
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 600.0,
        h: 400.0,
    };

    fn overlaps(a: &Tile, b: &Tile) -> bool {
        let e = 1e-6;
        a.x + e < b.x + b.w && b.x + e < a.x + a.w && a.y + e < b.y + b.h && b.y + e < a.y + a.h
    }

    #[test]
    fn classic_example_areas_bounds_and_no_overlap() {
        // Exemplo do artigo original: 6, 6, 4, 3, 2, 2, 1.
        let items: Vec<(u32, u64)> = [6, 6, 4, 3, 2, 2, 1]
            .iter()
            .enumerate()
            .map(|(i, &s)| (i as u32, s))
            .collect();
        let t = squarify(&items, AREA);
        assert_eq!(t.len(), 7);
        let total: f64 = t.iter().map(|r| r.w * r.h).sum();
        assert!((total - 240_000.0).abs() < 1e-6);
        for (r, &(_, s)) in t.iter().zip(&items) {
            assert!(
                (r.w * r.h - s as f64 * 10_000.0).abs() < 1e-6,
                "área proporcional"
            );
            assert!(r.x >= -1e-9 && r.y >= -1e-9);
            assert!(r.x + r.w <= 600.0 + 1e-6 && r.y + r.h <= 400.0 + 1e-6);
        }
        for a in 0..t.len() {
            for b in a + 1..t.len() {
                assert!(!overlaps(&t[a], &t[b]), "{:?} × {:?}", t[a], t[b]);
            }
        }
        // Squarified: nenhuma proporção absurda neste caso.
        for r in &t {
            assert!(r.w.max(r.h) / r.w.min(r.h) < 3.0, "{r:?}");
        }
    }

    #[test]
    fn degenerate_inputs() {
        assert!(squarify(&[], AREA).is_empty());
        assert!(squarify(&[(1, 0), (2, 0)], AREA).is_empty());
        assert!(squarify(&[(1, 5)], Rect { w: 0.0, ..AREA }).is_empty());
        let one = squarify(&[(9, 1), (8, 0)], AREA);
        assert_eq!(
            one,
            vec![Tile {
                id: 9,
                x: 0.0,
                y: 0.0,
                w: 600.0,
                h: 400.0,
                size: 1
            }]
        );
        // Um gigante e muitos minúsculos: nada some, nada sai da área.
        let mut items = vec![(0u32, 1_000_000_000u64)];
        items.extend((1..500).map(|i| (i, 1)));
        let t = squarify(&items, AREA);
        assert_eq!(t.len(), 500);
        assert!(t
            .iter()
            .all(|r| r.x + r.w <= 600.0 + 1e-6 && r.y + r.h <= 400.0 + 1e-6));
    }
}
