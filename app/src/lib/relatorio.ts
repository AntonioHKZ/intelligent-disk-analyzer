// Relatório exportável (Fase 4, etapa 4; ADR 0014): montado aqui a partir do
// que o núcleo já calculou e entregue como download da própria janela. O
// código do app não grava nada fora da pasta de dados: quem salva é o WebView2,
// na pasta Downloads.

import type { Alerta, Bloco, Categoria, EstadoDup, Mudancas, Resumo } from './api'
import { CATEGORIA } from './nomes'
import { tamanho } from './formato'

export type DadosRelatorio = {
  unidade: string
  rotulo: string
  total: number
  livre: number
  quando: Date
  resumo: Resumo | null
  alertas: Alerta[]
  textoAlerta: (a: Alerta) => { titulo: string; texto: string }
  mudancas: Mudancas | null
  duplicados: EstadoDup | null
  ordem: readonly string[]
  /** Caminhos completos (padrão: a pasta do perfil vira %USERPROFILE%). */
  caminhosCompletos: boolean
}

/** Abrevia `C:\Users\<nome>` para não espalhar o nome do usuário. */
export function caminho(p: string, completo: boolean) {
  return completo ? p : p.replace(/^([A-Za-z]:\\Users\\)[^\\]+/i, '%USERPROFILE%')
}

function esc(s: string) {
  return s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!)
}

const dataBr = (d: Date) =>
  d.toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' })

function linhasCategorias(d: DadosRelatorio): [string, number][] {
  if (!d.resumo) return []
  return d.ordem
    .map((c) => [c, d.resumo!.categorias.find(([k]) => k === c)?.[1] ?? 0] as [string, number])
    .filter(([, v]) => v > 0)
}

function maiores(d: DadosRelatorio): Bloco[] {
  if (!d.resumo) return []
  const vistos = new Map<string, number>()
  return d.resumo.blocos.filter((b) => {
    const n = vistos.get(b.categoria) ?? 0
    vistos.set(b.categoria, n + 1)
    return n < 3
  })
}

export function montarHtml(d: DadosRelatorio): string {
  const c = (p: string) => esc(caminho(p, d.caminhosCompletos))
  const usado = d.total - d.livre
  const secoes: string[] = []
  const cats = linhasCategorias(d)
  if (cats.length) {
    secoes.push(`<h2>Espaço por categoria</h2><table><tr><th>Categoria</th><th class="n">Espaço</th><th class="n">Parte</th></tr>${cats
      .map(([k, v]) => `<tr><td>${esc(CATEGORIA[k] ?? k)}</td><td class="n">${tamanho(v)}</td><td class="n">${((v / d.resumo!.total) * 100).toFixed(1).replace('.', ',')}%</td></tr>`)
      .join('')}</table>`)
    const m = maiores(d)
    if (m.length)
      secoes.push(`<h2>Maiores itens de cada categoria</h2><table><tr><th>Categoria</th><th>Item</th><th>Caminho</th><th class="n">Espaço</th></tr>${m
        .map((b) => `<tr><td>${esc(CATEGORIA[b.categoria] ?? b.categoria)}</td><td>${esc(b.dono ?? b.oque.split('. ')[0])}</td><td class="p">${c(b.pasta)}</td><td class="n">${tamanho(b.tamanho)}</td></tr>`)
        .join('')}</table>`)
  }
  secoes.push(
    `<h2>Alertas</h2>${d.alertas.length
      ? `<ul>${d.alertas.map((a) => { const t = d.textoAlerta(a); return `<li><strong>${esc(t.titulo)}</strong><br>${esc(t.texto)}<br><span class="p">${c(a.pasta)}</span></li>` }).join('')}</ul>`
      : '<p>Nenhum alerta: nada ficou fora das referências.</p>'}`,
  )
  if (d.mudancas) {
    const t = d.mudancas.depois - d.mudancas.antes
    secoes.push(`<h2>O que mudou desde a análise de ${dataBr(new Date(d.mudancas.desde * 1000))}</h2><p>${t >= 0 ? 'Cresceu' : 'Diminuiu'} ${tamanho(Math.abs(t))} no total.</p>${d.mudancas.itens.length
      ? `<table><tr><th>Mudança</th><th>Caminho</th><th class="n">Antes</th><th class="n">Depois</th></tr>${d.mudancas.itens
          .map((m) => `<tr><td>${esc(m.tipo)}</td><td class="p">${c(m.pasta)}</td><td class="n">${tamanho(m.antes)}</td><td class="n">${tamanho(m.depois)}</td></tr>`)
          .join('')}</table>`
      : ''}`)
  }
  if (d.duplicados?.fase === 'pronto') {
    const g = d.duplicados.grupos
    secoes.push(`<h2>Arquivos duplicados</h2><p>${d.duplicados.quantos_grupos} grupos · ${tamanho(d.duplicados.recuperavel)} em cópias (mantendo uma de cada).</p>${g.length
      ? `<table><tr><th>Categoria</th><th class="n">Tamanho</th><th>Arquivos</th></tr>${g
          .slice(0, 100)
          .map((x) => `<tr><td>${esc(CATEGORIA[x.categoria] ?? x.categoria)}</td><td class="n">${tamanho(x.tamanho)} × ${x.arquivos.length}</td><td class="p">${x.arquivos.map((f) => c(f.pasta)).join('<br>')}</td></tr>`)
          .join('')}</table>`
      : ''}`)
  }
  return `<!DOCTYPE html>
<html lang="pt-BR"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Relatório de ${esc(d.unidade)} (${dataBr(d.quando)})</title>
<style>
body{font-family:"Segoe UI",system-ui,sans-serif;max-width:1000px;margin:32px auto;padding:0 20px;color:#15171c;line-height:1.45}
h1{font-size:24px;margin:0 0 4px}h2{font-size:18px;margin:28px 0 8px;border-bottom:1px solid #e4e6eb;padding-bottom:4px}
table{border-collapse:collapse;width:100%;font-size:14px}th,td{text-align:left;padding:5px 8px;border-bottom:1px solid #eef0f3;vertical-align:top}
th{color:#5b606d;font-weight:600}.n{text-align:right;white-space:nowrap;font-variant-numeric:tabular-nums}
.p{font-family:Consolas,"Cascadia Mono",monospace;font-size:12px;word-break:break-all;color:#3b3f4a}
.sub{color:#5b606d}li{margin-bottom:10px}
</style></head><body>
<h1>Relatório de ${esc(d.unidade)}${d.rotulo ? ` (${esc(d.rotulo)})` : ''}</h1>
<p class="sub">Intelligent Disk Analyzer · ${dataBr(d.quando)} · ${tamanho(usado)} usados de ${tamanho(d.total)} · ${tamanho(d.livre)} livres.
Só leitura: nada foi alterado no disco.${d.caminhosCompletos ? '' : ' A pasta do perfil aparece como %USERPROFILE%.'}</p>
${secoes.join('\n')}
</body></html>
`
}

/** CSV com `;` (o separador do Excel em português) e BOM UTF-8. */
export function montarCsv(d: DadosRelatorio): string {
  const campo = (s: string | number) => {
    // Um nome começado por = + - @ viraria fórmula no Excel: o apóstrofo o mantém texto.
    const t = typeof s === 'string' && /^[=+\-@\t\r]/.test(s) ? `'${s}` : String(s)
    return /[;"\n\r]/.test(t) ? `"${t.replace(/"/g, '""')}"` : t
  }
  const linhas: (string | number)[][] = [['secao', 'tipo', 'nome', 'caminho', 'bytes', 'referencia_bytes', 'detalhe']]
  for (const [k, v] of linhasCategorias(d)) linhas.push(['categoria', k, CATEGORIA[k] ?? k, '', v, '', ''])
  for (const b of maiores(d)) linhas.push(['maior_item', b.categoria, b.dono ?? '', caminho(b.pasta, d.caminhosCompletos), b.tamanho, '', b.oque])
  for (const a of d.alertas) linhas.push(['alerta', a.tipo, a.rotulo, caminho(a.pasta, d.caminhosCompletos), a.medido, a.referencia ?? '', a.fonte])
  for (const m of d.mudancas?.itens ?? []) linhas.push(['mudanca', m.tipo, '', caminho(m.pasta, d.caminhosCompletos), m.depois, m.antes, ''])
  if (d.duplicados?.fase === 'pronto')
    d.duplicados.grupos.forEach((g, i) => {
      for (const f of g.arquivos) linhas.push(['duplicado', g.categoria, `grupo ${i + 1}`, caminho(f.pasta, d.caminhosCompletos), g.tamanho, '', ''])
    })
  return '\uFEFF' + linhas.map((l) => l.map(campo).join(';')).join('\r\n') + '\r\n'
}

/** Entrega o arquivo como download da janela (o WebView2 salva em Downloads). */
export function baixar(nome: string, conteudo: string, tipo: string) {
  const url = URL.createObjectURL(new Blob([conteudo], { type: tipo }))
  const a = document.createElement('a')
  a.href = url
  a.download = nome
  document.body.appendChild(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 60_000)
}

export type { Categoria }
