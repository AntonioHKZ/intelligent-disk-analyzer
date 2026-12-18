<script lang="ts">
  // Espaço usado na unidade a cada análise: uma série, linha (a variação
  // some num eixo que começa em zero), cruz e dica ao passar o mouse.
  import type { Ponto } from './api'
  import { tamanho } from './formato'

  let { pontos }: { pontos: Ponto[] } = $props()

  const ALT = 170
  const M = { cima: 22, baixo: 26, esq: 8, dir: 10 }
  let largura = $state(600)
  let foco = $state<number | null>(null)

  const data = (u: number, ano = false) =>
    new Date(u * 1000).toLocaleDateString('pt-BR', ano ? { day: 'numeric', month: 'short', year: 'numeric' } : { day: 'numeric', month: 'short' })
  const dataHora = (u: number) =>
    new Date(u * 1000).toLocaleString('pt-BR', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })

  const escala = $derived.by(() => {
    const us = pontos.map((p) => p.usado)
    let lo = Math.min(...us), hi = Math.max(...us)
    const folga = Math.max((hi - lo) * 0.15, hi * 0.002, 1)
    lo -= folga
    hi += folga
    const t0 = pontos[0]?.unix ?? 0
    const t1 = pontos[pontos.length - 1]?.unix ?? 1
    const w = Math.max(10, largura - M.esq - M.dir)
    const h = ALT - M.cima - M.baixo
    const x = (u: number) => M.esq + (t1 > t0 ? ((u - t0) / (t1 - t0)) * w : w / 2)
    const y = (v: number) => M.cima + (1 - (v - lo) / (hi - lo)) * h
    return { x, y }
  })
  const caminho = $derived(pontos.map((p, i) => `${i ? 'L' : 'M'}${escala.x(p.unix).toFixed(1)},${escala.y(p.usado).toFixed(1)}`).join(''))
  const primeiro = $derived(pontos[0])
  const ultimo = $derived(pontos[pontos.length - 1])
  const delta = $derived(ultimo && primeiro ? ultimo.usado - primeiro.usado : 0)

  function mover(ev: PointerEvent) {
    const b = (ev.currentTarget as SVGElement).getBoundingClientRect()
    const mx = ev.clientX - b.left
    let melhor = 0
    pontos.forEach((p, i) => {
      if (Math.abs(escala.x(p.unix) - mx) < Math.abs(escala.x(pontos[melhor].unix) - mx)) melhor = i
    })
    foco = melhor
  }
</script>

{#if pontos.length < 2}
  <p class="vazio">
    O histórico começa nesta análise. Cada nova análise desta unidade acrescenta um ponto aqui,
    e você vê se o disco está enchendo.
  </p>
{:else}
  <p class="resumo">
    <strong class="num">{delta >= 0 ? '+' : '−'}{tamanho(Math.abs(delta))}</strong>
    desde {data(primeiro.unix, true)} · {pontos.length} análises
  </p>
  <div class="grafico" bind:clientWidth={largura}>
    <svg width={largura} height={ALT} role="img" aria-label={`Espaço usado de ${data(primeiro.unix)} a ${data(ultimo.unix)}: de ${tamanho(primeiro.usado)} para ${tamanho(ultimo.usado)}`}
      onpointermove={mover} onpointerleave={() => (foco = null)}>
      <line class="eixo" x1={M.esq} x2={largura - M.dir} y1={ALT - M.baixo} y2={ALT - M.baixo} />
      <path class="linha" d={caminho} />
      {#if foco !== null}
        {@const p = pontos[foco]}
        <line class="cruz" x1={escala.x(p.unix)} x2={escala.x(p.unix)} y1={M.cima} y2={ALT - M.baixo} />
        <circle class="marca" cx={escala.x(p.unix)} cy={escala.y(p.usado)} r="5" />
      {:else}
        <circle class="marca" cx={escala.x(ultimo.unix)} cy={escala.y(ultimo.usado)} r="5" />
        <text class="valor" x={escala.x(ultimo.unix) - 10} y={Math.max(12, escala.y(ultimo.usado) - 10)} text-anchor="end">{tamanho(ultimo.usado)}</text>
      {/if}
      <text class="rot" x={M.esq} y={ALT - 6}>{data(primeiro.unix)}</text>
      <text class="rot" x={largura - M.dir} y={ALT - 6} text-anchor="end">{data(ultimo.unix)}</text>
    </svg>
    {#if foco !== null}
      {@const p = pontos[foco]}
      <div class="dica" style={`left:${Math.min(escala.x(p.unix) + 12, largura - 170)}px;top:${Math.max(0, escala.y(p.usado) - 52)}px`}>
        <span>{dataHora(p.unix)}</span>
        <strong class="num">{tamanho(p.usado)} usados</strong>
        <span class="num">{tamanho(p.total - p.usado)} livres</span>
      </div>
    {/if}
  </div>
  <table class="sr">
    <caption>Espaço usado em cada análise</caption>
    <thead><tr><th>Data</th><th>Usado</th><th>Livre</th></tr></thead>
    <tbody>
      {#each pontos.slice(-30) as p, k (k)}
        <tr><td>{dataHora(p.unix)}</td><td>{tamanho(p.usado)}</td><td>{tamanho(p.total - p.usado)}</td></tr>
      {/each}
    </tbody>
  </table>
{/if}

<style>
  .vazio { color: var(--ida-text-muted); margin: 0; line-height: 1.5; }
  .resumo { margin: 0 0 var(--ida-space-3); color: var(--ida-text-muted); }
  .resumo strong { color: var(--ida-text); font-size: var(--ida-text-lg); margin-right: 6px; }
  .grafico { position: relative; }
  svg { display: block; touch-action: none; }
  .eixo { stroke: var(--ida-line); stroke-width: 1; }
  .linha { fill: none; stroke: #7d96ff; stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
  .cruz { stroke: var(--ida-text-muted); stroke-width: 1; stroke-dasharray: 3 3; }
  .marca { fill: #7d96ff; stroke: var(--ida-surface); stroke-width: 2; }
  .rot { fill: var(--ida-text-muted); font-size: 11px; }
  .valor { fill: var(--ida-text); font-size: 12px; font-weight: 700; }
  .dica { position: absolute; pointer-events: none; background: rgba(15, 16, 21, .95); border: 1px solid var(--ida-line); border-radius: 10px;
    padding: 8px 12px; display: grid; gap: 2px; font-size: var(--ida-text-sm); min-width: 150px; box-shadow: 0 8px 24px rgba(0, 0, 0, .4); }
  .dica span { color: var(--ida-text-muted); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
</style>
