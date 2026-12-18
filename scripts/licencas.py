"""Licenças de terceiros que vão no instalador (ADR 0017).

Reúne os textos de licença das dependências que entram nos executáveis
(`cargo metadata`, só Windows, sem as de build e de teste) e na interface
(dependências de produção e o Svelte, cujo código vai no pacote).
Uso: python scripts/licencas.py <arquivo de saída>
"""
import json, pathlib, subprocess, sys

RAIZ = pathlib.Path(__file__).resolve().parent.parent
PREFIXOS = ("license", "licence", "copying", "copyright", "notice", "unlicense")


def textos(pasta):
    if not pasta.is_dir():
        return []
    achados = [f for f in sorted(pasta.iterdir()) if f.is_file() and f.name.lower().startswith(PREFIXOS)]
    return [f.read_text(encoding="utf-8", errors="replace").strip() for f in achados]


def crates():
    m = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"],
        cwd=RAIZ, check=True, capture_output=True, encoding="utf-8").stdout)
    pacotes = {p["id"]: p for p in m["packages"]}
    nos = {n["id"]: n for n in m["resolve"]["nodes"]}
    fila = [i for i, p in pacotes.items() if p["name"] in ("ida-app", "ida-broker")]
    vistos = set(fila)
    while fila:
        for d in nos[fila.pop()]["deps"]:
            normal = any(k["kind"] is None for k in d["dep_kinds"])
            if normal and d["pkg"] not in vistos:
                vistos.add(d["pkg"])
                fila.append(d["pkg"])
    for i in vistos:
        p = pacotes[i]
        if p["source"]:
            yield p["name"], p["version"], p["license"] or "ver o texto", textos(pathlib.Path(p["manifest_path"]).parent)


def npm():
    for nome in ("@tauri-apps/api", "svelte"):
        pasta = RAIZ / "app" / "node_modules" / nome
        p = json.loads((pasta / "package.json").read_text(encoding="utf-8"))
        yield nome, p["version"], p.get("license", "ver o texto"), textos(pasta)


def main():
    itens = sorted([*crates(), *npm()], key=lambda x: (x[0].lower(), x[1]))
    grupos = {}  # o mesmo texto aparece uma vez só
    for nome, versao, _, ts in itens:
        for t in ts:
            grupos.setdefault(t, []).append(f"{nome} {versao}")
    sem = [f"{n} {v} ({l})" for n, v, l, ts in itens if not ts]
    linhas = ["Intelligent Disk Analyzer: componentes de terceiros", "", f"{len(itens)} componentes, usados sem modificação. Código-fonte de cada um:",
              "https://crates.io/crates/<nome> ou https://www.npmjs.com/package/<nome>", ""]
    linhas += [f"  {n} {v}: {l}" for n, v, l, _ in itens]
    if sem:
        linhas += ["", "Sem arquivo de licença no pacote (vale a licença declarada, no repositório de cada um):", ""]
        linhas += [f"  {s}" for s in sem]
    for t, quem in grupos.items():
        linhas += ["", "=" * 78, ", ".join(quem), "-" * 78, t]
    pathlib.Path(sys.argv[1]).write_text("\r\n".join("\n".join(linhas).splitlines()) + "\r\n", encoding="utf-8-sig", newline="")
    print(f"{len(itens)} componentes, {len(grupos)} textos, {len(sem)} sem arquivo")


main()
