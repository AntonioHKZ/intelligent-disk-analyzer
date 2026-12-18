<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { api, ATRIB, OUTROS, type Achado, type Anotacao, type Alerta, type Aplicativo, type Atualizacao, type Bloco, type Categoria, type Componentes, type EstadoCopia, type EstadoDup, type Execucao, type LixeiraUnidade, type Executado, type ItemSimulado, type PastaConhecida, type Transferencia, type Mudancas, type Resumo, type Item, type Jogo, type LinhaArvore, type Ordem, type Ponto, type Porque, type Progresso, type Rapida, type RegrasEstado, type Retangulo, type Tipo, type Unidade } from './lib/api'
  import { numero, tamanho } from './lib/formato'
  import { amigavel, CAMADA, CATEGORIA, CONFIANCA, CORES, COR_OUTROS, corCategoria, corCategoriaResolvida, ORDEM_CATEGORIAS, SEGURANCA, texturaDe, type Textura } from './lib/nomes'
  import UsoNoTempo from './lib/UsoNoTempo.svelte'
  import logo from './assets/logo.png'
  import { baixar, montarCsv, montarHtml } from './lib/relatorio'

  /** Altura de uma linha da lista (px) e itens pedidos por vez ao núcleo. */
  const LINHA = 56
  const BLOCO = 200
  const MINIMOS = [
    { v: 0, t: 'Qualquer tamanho' },
    { v: 10e6, t: 'Acima de 10 MB' },
    { v: 100e6, t: 'Acima de 100 MB' },
    { v: 1e9, t: 'Acima de 1 GB' },
    { v: 10e9, t: 'Acima de 10 GB' },
  ]

  let unidades = $state<Unidade[]>([])
  let unidade = $state<Unidade | null>(null)
  let progresso = $state<Progresso | null>(null)
  let erro = $state<string | null>(null)
  let tela = $state<'painel' | 'explorador' | 'jogos' | 'aplicativos' | 'diagnostico' | 'plano' | 'transferencias'>('painel')
  let listaJogos = $state<Jogo[] | null>(null)
  const soJogos = $derived((listaJogos ?? []).filter((j) => j.tipo === 'jogo'))
  const outrosDosLaunchers = $derived((listaJogos ?? []).filter((j) => j.tipo !== 'jogo'))
  let raizItens = $state<Item[]>([])
  let arquivosGrandes = $state<Achado[]>([])
  const maioresArquivos = $derived(arquivosGrandes.filter((f) => !f.ignorado).slice(0, 8))
  let historico = $state<Ponto[]>([])
  let rapida = $state(false)
  let podeRapida = $state<Rapida | null>(null)
  let emRapida = $state(false)
  /** Última análise salva de cada unidade (segundos Unix). */
  let ultimas = $state<Record<string, number>>({})
  let regras = $state<RegrasEstado | null>(null)
  /** Espaço por categoria e maiores blocos da análise atual (Painel). */
  let resumo = $state<Resumo | null>(null)
  let listaApps = $state<Aplicativo[] | null>(null)
  /** O que mudou desde a análise salva anterior (null: não há com o que comparar). */
  let mudancas = $state<Mudancas | null>(null)
  let listaAlertas = $state<Alerta[] | null>(null)
  let dup = $state<EstadoDup | null>(null)
  let caminhosCompletos = $state(false)
  /** Plano de operações (ADR 0015): por enquanto só simulação. */
  let plano = $state<number[]>([])
  let simulacao = $state<ItemSimulado[] | null>(null)
  let simulando = $state(false)
  let permitido = $state(false)
  let confirmando = $state(false)
  let executando = $state(false)
  let execucao = $state<Executado[] | null>(null)
  let historicoOps = $state<Execucao[]>([])
  let listaLixeiras = $state<LixeiraUnidade[]>([])
  let esvaziando = $state<string | null>(null)
  let confirmarLixeira = $state<string | null>(null)
  let avisoLixeira = $state('')
  let comp = $state<Componentes | null>(null)
  let listaTransf = $state<Transferencia[] | null>(null)
  let pastasWin = $state<PastaConhecida[]>([])
  let copia = $state<EstadoCopia | null>(null)
  /** Cópia esperando confirmação: (nó, letra do destino). */
  let confirmarCopia = $state<[number, string] | null>(null)
  /** Itens que a última simulação aprovou. */
  const aprovados = $derived((simulacao ?? []).filter((r) => r.ok))
  let relatorioAviso = $state('')
  let categoriaBusca = $state<Categoria | ''>('')
  /** Categoria em destaque no mapa (as outras ficam apagadas). */
  let foco = $state<string | null>(null)
  /** Texturas no mapa: escolha do usuário, ou ligadas pelo modo de alto contraste. */
  let texturas = $state(localStorage.getItem('ida-texturas') === '1' || matchMedia('(forced-colors: active)').matches)
  let regrasAviso = $state('')
  let atual = $state<Atualizacao | null>(null)
  let atualizando = $state<'' | 'procurando' | 'instalando'>('')
  let atualErro = $state('')
  let infoSobre = $state<{ versao: string; pasta_programa: string; pasta_dados: string; administrador: boolean } | null>(null)

  // Explorador: pasta atual e lista virtualizada (só as linhas visíveis existem).
  let no = $state(0)
  let trilha = $state<[number, string][]>([])
  let ordem = $state<Ordem>('alocado')
  let total = $state(0)
  let alocadoPasta = $state(0)
  let ativo = $state(0)
  let rolagem = $state(0)
  let alturaLista = $state(0)
  let versao = $state(0)
  type Linha = Item | Achado | LinhaArvore
  let linhas = new Map<number, Linha>()
  let blocos = new Set<number>()
  let geracao = 0
  let lista = $state<HTMLDivElement | null>(null)
  let campoBusca = $state<HTMLInputElement | null>(null)
  let anuncio = $state('')
  /** Título principal das telas sem um visível (o Painel tem o dele). */
  const TITULOS: Record<string, string> = {
    explorador: 'Explorador', jogos: 'Jogos', aplicativos: 'Aplicativos', diagnostico: 'Diagnóstico', transferencias: 'Transferências', plano: 'Plano',
  }
  let editandoNota = $state(false)
  let textoNota = $state('')
  let campoNota = $state<HTMLInputElement | null>(null)
  let explicar = $state(false)
  let explicacao = $state<Porque | null>(null)

  // Busca na pasta atual
  let busca = $state('')
  let tipo = $state<Tipo>('tudo')
  let minimo = $state(0)
  let encontrados = $state(0)
  let emBusca = $state(false)

  // Treemap
  let retangulos = $state<Retangulo[]>([])
  let canvas = $state<HTMLCanvasElement | null>(null)
  let caixa = $state<HTMLDivElement | null>(null)
  let dica = $state<{ x: number; y: number; nome: string; tam: string; cat: string } | null>(null)

  const analisando = $derived(progresso?.fase === 'analisando')
  const pronto = $derived(progresso?.fase === 'concluido')
  const usadoDisco = $derived(unidade ? unidade.total - unidade.livre : 0)
  const somaTotal = $derived(unidades.reduce((s, u) => s + u.total, 0))
  const somaUsado = $derived(unidades.reduce((s, u) => s + u.total - u.livre, 0))
  const fatia = $derived.by(() => {
    const top = raizItens.slice(0, 6)
    const resto = raizItens.slice(6).reduce((s, i) => s + i.alocado, 0)
    return { top, resto }
  })
  const visiveis = $derived.by(() => {
    const ini = Math.max(0, Math.floor(rolagem / LINHA) - 6)
    const fim = Math.min(total, Math.ceil((rolagem + alturaLista) / LINHA) + 6)
    return Array.from({ length: Math.max(0, fim - ini) }, (_, k) => ini + k)
  })
  const selecionado = $derived(pegar(ativo, versao))
  const nomePasta = $derived(trilha.length > 1 ? amigavel(trilha[trilha.length - 1][1], trilha.length === 2).nome : trilha[0]?.[1] ?? '')

  /** Linha `i` da lista; `v` só existe para a interface redesenhar quando chega um bloco. */
  function pegar(i: number, v: number): Linha | undefined {
    void v
    return linhas.get(i)
  }

  onMount(async () => {
    try {
      ;[unidades, podeRapida] = await Promise.all([api.unidades(), api.rapida()])
      rapida = podeRapida.modo === 'elevado'
      await carregarUltimas()
    } catch (e) {
      erro = String(e)
    }
    regras = await api.regras().catch(() => null)
    infoSobre = await api.sobre().catch(() => null)
    atual = await api.atualizacao().catch(() => null)
    // A busca diária começa 5 s depois de abrir.
    setTimeout(() => { if (!atualizando) api.atualizacao().then((a) => (atual = a)).catch(() => {}) }, 12_000)
    // A busca automática roda alguns segundos depois de abrir.
    setTimeout(async () => (regras = (await api.regras().catch(() => null)) ?? regras), 9000)
  })

  async function atualizar(passo: 'procurando' | 'instalando') {
    atualizando = passo
    atualErro = ''
    try {
      if (passo === 'procurando') atual = await api.atualizacaoProcurar()
      else await api.atualizacaoInstalar()
    } catch (e) {
      atualErro = String(e)
    } finally {
      atualizando = ''
    }
  }

  async function procurarRegras() {
    if (!regras) return
    const antes = regras.ativa.versao
    regras = { ...regras, procurando: true }
    try {
      regras = await api.regrasProcurar()
      regrasAviso = regras.ativa.versao !== antes
        ? `Regras atualizadas para a versão ${regras.ativa.versao}. Valem a partir da próxima análise.`
        : regras.erro ? 'Não foi possível procurar agora.' : 'As regras já estão em dia.'
    } catch (e) {
      regrasAviso = String(e)
      regras = await api.regras().catch(() => regras)
    }
  }

  async function ajustarRegras(atualizar: boolean, fixar: number | null) {
    try {
      const antes = regras?.ativa.versao
      regras = await api.regrasAjustar(atualizar, fixar)
      regrasAviso = regras.ativa.versao !== antes
        ? `Agora em uso: versão ${regras.ativa.versao}. Vale a partir da próxima análise.`
        : 'Ajuste salvo.'
    } catch (e) {
      regrasAviso = String(e)
    }
  }

  /** "2026-12-13" → "13/12/2026". */
  const dataBr = (d: string) => (/^\d{4}-\d{2}-\d{2}$/.test(d) ? d.split('-').reverse().join('/') : d)

  function situacaoRegras(r: RegrasEstado) {
    if (r.procurando) return 'Procurando versão nova…'
    const auto = r.atualizar ? '' : ' Busca automática desligada.'
    if (!r.ultima) return `Ainda não procurou versão nova.${auto}`
    if (r.erro) return `Última busca ${haQuanto(r.ultima)}: não foi possível (${r.erro}).${auto}`
    return `Última busca ${haQuanto(r.ultima)}: em dia.${auto}`
  }

  async function carregarUltimas() {
    const r: Record<string, number> = {}
    for (const u of unidades) {
      const x = await api.ultima(u.letra).catch(() => null)
      if (x) r[u.letra] = x.unix
    }
    ultimas = r
  }

  /** "há 5 min", "há 2 h", "ontem", "há 3 dias". */
  function haQuanto(unix: number) {
    const s = Date.now() / 1000 - unix
    if (s < 90) return 'agora há pouco'
    if (s < 3600) return `há ${Math.round(s / 60)} min`
    if (s < 86400) return `há ${Math.round(s / 3600)} h`
    if (s < 2 * 86400) return 'ontem'
    return `há ${Math.round(s / 86400)} dias`
  }

  /** Abre a última análise salva: instantâneo, mas pode estar desatualizada. */
  async function abrirSalva(u: Unidade) {
    erro = null
    unidade = u
    emRapida = false
    try {
      await api.abrirUltima(u.letra)
    } catch (e) {
      erro = String(e)
      return
    }
    acompanhar()
  }

  async function analisar(u: Unidade) {
    erro = null
    unidade = u
    // A MFT só existe no NTFS; nas outras unidades, a leitura padrão.
    emRapida = rapida && podeRapida?.modo !== 'indisponivel' && u.sistema === 'NTFS'
    try {
      await api.analisar(u.letra, emRapida)
    } catch (e) {
      erro = String(e)
      return
    }
    quartoDito = 0
    anunciar(`Analisando ${u.letra}:`)
    acompanhar()
  }

  /** Leitores de tela ouvem o começo, cada quarto e o fim, e não cada atualização. */
  let quartoDito = -1
  function anunciarAndamento(bytes: number) {
    const usado = unidade ? unidade.total - unidade.livre : 0
    const quarto = usado > 0 ? Math.min(3, Math.floor((bytes / usado) * 4)) : 0
    if (quartoDito >= 0 && quarto > quartoDito) {
      quartoDito = quarto
      anunciar(`${quarto * 25}% analisado`)
    }
  }

  async function acompanhar() {
    try {
      progresso = await api.progresso()
    } catch (e) {
      // Uma falha passageira não deve parar o acompanhamento da análise.
      erro = String(e)
      setTimeout(acompanhar, 1000)
      return
    }
    if (progresso.fase === 'analisando') {
      anunciarAndamento(progresso.bytes)
      setTimeout(acompanhar, 250)
    } else if (progresso.fase === 'concluido') {
      anunciar(quartoDito >= 0 ? 'Análise concluída' : 'Análise aberta')
      quartoDito = -1
      const [r, m, h, rs] = await Promise.all([
        api.filhos(0, 'alocado', 0, 12),
        api.buscar(0, '', 'arquivos', 0),
        unidade ? api.historico(unidade.letra).catch(() => []) : Promise.resolve([]),
        api.resumo().catch(() => null),
      ])
      resumo = rs
      listaApps = null
      mudancas = null
      listaAlertas = null
      plano = []
      simulacao = null
      listaTransf = null
      api.mudancas().then((m) => (mudancas = m)).catch(() => {})
      foco = null
      // Os jogos dos launchers alimentam as recomendações do Painel.
      api.jogos().then((j) => (listaJogos = j)).catch(() => {})
      raizItens = r.itens
      historico = h
      arquivosGrandes = m.itens
      tela = 'painel'
      await abrir(0, false)
      // O snapshot desta análise é gravado logo depois; atualiza "Abrir análise de...".
      if (!progresso.salva_em) setTimeout(carregarUltimas, 4000)
    } else if (progresso.fase === 'falhou') {
      erro = progresso.erro
    }
  }

  async function mostrarJogos() {
    tela = 'jogos'
    try {
      listaJogos = await api.jogos()
      anunciar(`${soJogos.length} jogos encontrados`)
    } catch (e) {
      erro = String(e)
    }
  }

  /** Tempo desde a última vez jogado, em palavras. */
  function desde(unix: number | null) {
    if (!unix) return null
    const dias = Math.floor((Date.now() / 1000 - unix) / 86400)
    if (dias < 1) return 'jogado hoje'
    if (dias < 2) return 'jogado ontem'
    if (dias < 60) return `jogado há ${dias} dias`
    if (dias < 730) return `jogado há ${Math.round(dias / 30)} meses`
    return `jogado há ${Math.round(dias / 365)} anos`
  }

  function anunciar(t: string) {
    anuncio = ''
    tick().then(() => (anuncio = t))
  }

  /** Abre a pasta `id` como alto da árvore; com `foco`, abre o caminho até
   *  esse item e o deixa selecionado. */
  async function abrir(id: number, mostrar = true, foco?: number) {
    const g = ++geracao
    try {
      const [t, est] = await Promise.all([api.trilha(id), api.arvore(id, ordem, foco ?? null)])
      if (g !== geracao) return
      busca = ''
      tipo = 'tudo'
      minimo = 0
      emBusca = false
      no = id
      trilha = t
      total = est.total
      alocadoPasta = est.alocado
      linhas = new Map()
      blocos = new Set()
      ativo = est.posicao ?? 0
      versao++
      if (mostrar) tela = 'explorador'
      await tick()
      if (lista) lista.scrollTop = 0
      rolagem = 0
      mostrarLinha(ativo)
      requestAnimationFrame(desenhar)
      if (mostrar) anunciar(`${nomePasta}: ${numero(total)} itens, ${tamanho(alocadoPasta)}`)
    } catch (e) {
      erro = String(e)
    }
  }

  /** Abre ou fecha a pasta da linha `i` na árvore. */
  async function alternar(i: number, aberta: boolean) {
    const it = pegar(i, versao)
    if (!it || !it.tem_filhos || emBusca) return
    const g = ++geracao
    try {
      const est = await api.arvoreAbrir(it.id, aberta)
      if (g !== geracao) return
      // As linhas até `i` não mudam; as de baixo são pedidas de novo.
      linhas = new Map([...linhas].filter(([k]) => k < i).concat([[i, { ...it, aberta }]]))
      blocos = new Set()
      total = est.total
      versao++
      garantir()
      anunciar(aberta ? 'aberta' : 'fechada')
    } catch (e) {
      erro = String(e)
    }
  }

  /** Pede ao núcleo os blocos que cobrem as linhas visíveis e ainda não chegaram. */
  function garantir() {
    if (emBusca || total === 0 || visiveis.length === 0) return
    const b0 = Math.floor(visiveis[0] / BLOCO)
    const b1 = Math.floor(visiveis[visiveis.length - 1] / BLOCO)
    for (let b = b0; b <= b1; b++) if (!blocos.has(b)) carregarBloco(b)
  }

  async function carregarBloco(b: number) {
    blocos.add(b)
    const g = geracao
    try {
      const r = await api.arvoreLinhas(b * BLOCO, BLOCO)
      if (g !== geracao) return
      r.forEach((it, k) => linhas.set(b * BLOCO + k, it))
      versao++
    } catch {
      blocos.delete(b)
    }
  }

  function aoRolar() {
    if (!lista) return
    rolagem = lista.scrollTop
    garantir()
  }

  function mostrarLinha(i: number) {
    if (!lista) return
    const topo = i * LINHA
    if (topo < lista.scrollTop) lista.scrollTop = topo
    else if (topo + LINHA > lista.scrollTop + lista.clientHeight) lista.scrollTop = topo + LINHA - lista.clientHeight
    rolagem = lista.scrollTop
    garantir()
  }

  function selecionar(i: number) {
    if (total === 0) return
    ativo = Math.max(0, Math.min(total - 1, i))
    mostrarLinha(ativo)
  }

  /** Entra na pasta da linha `i`; num resultado de busca, abre onde ele está. */
  function entrar(i: number) {
    const it = pegar(i, versao)
    if (!it) return
    if (it.tem_filhos) abrir(it.id)
    else if ('pai' in it) abrir(it.pai, true, it.id)
  }

  /** → na árvore: abre a pasta; se já aberta, vai ao primeiro filho. */
  function direita() {
    const it = pegar(ativo, versao)
    if (!it) return
    if (emBusca || !('nivel' in it)) return entrar(ativo)
    if (it.tem_filhos && !it.aberta) alternar(ativo, true)
    else if (it.aberta) selecionar(ativo + 1)
  }

  /** ← na árvore: fecha a pasta; se fechada, vai à pasta de cima. */
  async function esquerda() {
    const it = pegar(ativo, versao)
    if (!it || emBusca || !('nivel' in it)) return subir()
    if (it.aberta) return alternar(ativo, false)
    if (it.nivel === 0) return subir()
    for (let k = ativo - 1; k >= 0; k--) {
      const p = linhas.get(k)
      if (p && p.id === it.pai) return selecionar(k)
    }
    const est = await api.arvoreAbrir(it.pai, true)
    if (est.posicao !== null) selecionar(est.posicao)
  }

  function subir() {
    if (emBusca) return limparBusca()
    if (trilha.length > 1) abrir(trilha[trilha.length - 2][0], true, no)
  }

  function teclas(ev: KeyboardEvent) {
    const pagina = Math.max(1, Math.floor(alturaLista / LINHA) - 1)
    switch (ev.key) {
      case 'ArrowDown': selecionar(ativo + 1); break
      case 'ArrowUp': selecionar(ativo - 1); break
      case 'PageDown': selecionar(ativo + pagina); break
      case 'PageUp': selecionar(ativo - pagina); break
      case 'Home': selecionar(0); break
      case 'End': selecionar(total - 1); break
      case 'Enter': entrar(ativo); break
      case 'ArrowRight': direita(); break
      case 'ArrowLeft': esquerda(); break
      case 'Backspace': subir(); break
      case 'i': case 'I': alternarIgnorado(); break
      case 'n': case 'N': editarNota(); break
      case 'p': case 'P': explicar = !explicar; break
      case 'j': case 'J': marcarJogo(); break
      case 'a': case 'A': if (selecionado) alternarPlano(selecionado.id, rotulo(selecionado).nome); break
      default: return
    }
    ev.preventDefault()
  }

  function atalhos(ev: KeyboardEvent) {
    if (tela !== 'explorador' || !pronto) return
    const digitando = ev.target instanceof HTMLInputElement || ev.target instanceof HTMLSelectElement
    if ((ev.ctrlKey && ev.key.toLowerCase() === 'f') || (ev.key === '/' && !digitando)) {
      ev.preventDefault()
      campoBusca?.focus()
      campoBusca?.select()
    }
  }

  let esperaBusca: ReturnType<typeof setTimeout> | undefined
  function aoBuscar() {
    clearTimeout(esperaBusca)
    esperaBusca = setTimeout(buscar, 250)
  }

  async function buscar() {
    clearTimeout(esperaBusca)
    if (busca.trim() === '' && tipo === 'tudo' && minimo === 0 && !categoriaBusca) return abrir(no)
    const g = ++geracao
    try {
      const r = await api.buscar(no, busca, tipo, minimo, categoriaBusca)
      if (g !== geracao) return
      emBusca = true
      encontrados = r.encontrados
      total = r.itens.length
      linhas = new Map(r.itens.map((it, k) => [k, it]))
      ativo = 0
      versao++
      if (lista) lista.scrollTop = 0
      rolagem = 0
      anunciar(r.encontrados === 0 ? 'Nada encontrado' : `${numero(r.encontrados)} encontrados`)
    } catch (e) {
      erro = String(e)
    }
  }

  function teclasBusca(ev: KeyboardEvent) {
    if (ev.key === 'Escape') {
      ev.preventDefault()
      limparBusca()
    } else if (ev.key === 'Enter' || ev.key === 'ArrowDown') {
      ev.preventDefault()
      buscar().then(() => lista?.focus())
    }
  }

  function limparBusca() {
    busca = ''
    tipo = 'tudo'
    minimo = 0
    categoriaBusca = ''
    abrir(no).then(() => lista?.focus())
  }

  /** Atualiza o item `id` onde ele aparece (lista, Painel) com a anotação nova. */
  function aplicarAnotacao(id: number, a: Anotacao) {
    for (const [k, it] of linhas) if (it.id === id) linhas.set(k, { ...it, ...a })
    arquivosGrandes = arquivosGrandes.map((f) => (f.id === id ? { ...f, ...a } : f))
    versao++
  }

  async function anotar(it: Linha, ignorado: boolean, nota: string, jogo: boolean | null = it.jogo_marcado ?? null) {
    try {
      const a = await api.anotar(it.id, ignorado, nota, jogo)
      aplicarAnotacao(it.id, a)
      if (a.jogo_marcado !== (it.jogo_marcado ?? null)) await recarregarLinhas()
      return a
    } catch (e) {
      erro = String(e)
    }
  }

  /** A classificação mudou no núcleo: pede de novo as linhas visíveis. */
  async function recarregarLinhas() {
    if (emBusca) return buscar()
    geracao++
    linhas = new Map()
    blocos = new Set()
    versao++
    garantir()
    requestAnimationFrame(desenhar)
  }

  /** "É um jogo" / "Não é um jogo" / desfazer a marcação (tecla J). */
  async function marcarJogo() {
    const it = selecionado
    if (!it) return
    const proximo = it.jogo_marcado !== null && it.jogo_marcado !== undefined ? null : it.categoria !== 'jogo'
    const a = await anotar(it, it.ignorado, it.nota, proximo)
    if (a) anunciar(proximo === null ? 'Marcação desfeita' : proximo ? 'Marcado como jogo' : 'Marcado como não sendo jogo')
    // A classificação mudou: Painel, mapa e aplicativos refazem as contas.
    listaApps = null
    api.resumo().then((r) => (resumo = r)).catch(() => {})
    desenhar()
  }

  async function alternarIgnorado() {
    const it = selecionado
    if (!it) return
    const a = await anotar(it, !it.ignorado, it.nota)
    if (a) anunciar(a.ignorado ? `${rotulo(it).nome} ignorado` : `${rotulo(it).nome} não é mais ignorado`)
  }

  async function editarNota() {
    if (!selecionado) return
    textoNota = selecionado.nota
    editandoNota = true
    await tick()
    campoNota?.focus()
  }

  async function salvarNota() {
    if (!editandoNota) return // Enter já guardou; o blur do campo que some não grava de novo
    const it = selecionado
    editandoNota = false
    if (it && textoNota.trim() !== it.nota) {
      const a = await anotar(it, it.ignorado, textoNota)
      if (a) anunciar(a.nota ? 'Nota guardada' : 'Nota apagada')
    }
    lista?.focus()
  }

  function teclasNota(ev: KeyboardEvent) {
    if (ev.key === 'Enter') {
      ev.preventDefault()
      salvarNota()
    } else if (ev.key === 'Escape') {
      ev.preventDefault()
      editandoNota = false
      lista?.focus()
    }
  }

  /** Nome compreensível: só os itens da raiz da unidade têm nomes conhecidos. */
  function rotulo(it: Linha) {
    const naRaiz = 'nivel' in it ? it.nivel === 0 : !('pasta_de' in it)
    return amigavel(it.nome, no === 0 && naRaiz)
  }

  /** Cor da categoria do item (a mesma do mapa). */
  function corDe(it: Linha) {
    return corCategoria(it.categoria)
  }

  /** Base da porcentagem: a pasta que contém o item. */
  function base(it: Linha) {
    return 'pai_alocado' in it ? it.pai_alocado : alocadoPasta
  }

  function descrever(it: Linha) {
    const a = rotulo(it)
    const partes = [a.nome, it.pasta ? 'pasta' : 'arquivo', tamanho(it.alocado), `${pctTxt(it.alocado, base(it))} da pasta`]
    if ('pasta_de' in it) partes.push(`em ${it.pasta_de}`)
    if (it.atributos & ATRIB.ACESSO_NEGADO) partes.push('sem acesso')
    if (it.categoria !== 'desconhecido') partes.push(CATEGORIA[it.categoria])
    if (it.dono && it.dono !== it.nome) partes.push(`de ${it.dono}`)
    if (it.seguranca === 'protegido' || it.seguranca === 'nao-modificar') partes.push(SEGURANCA[it.seguranca])
    if (it.ignorado) partes.push('ignorado')
    if (it.nota) partes.push(`nota: ${it.nota}`)
    return partes.join(', ')
  }

  function arred(g: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
    g.beginPath()
    g.roundRect(x, y, w, h, Math.min(r, w / 2, h / 2))
  }

  async function desenhar() {
    if (!canvas || !caixa || tela !== 'explorador') return
    const w = caixa.clientWidth, h = caixa.clientHeight
    if (w < 10 || h < 10) return
    retangulos = await api.treemap(no, w, h)
    pintar()
  }

  function pintar() {
    if (!canvas || !caixa) return
    const w = caixa.clientWidth, h = caixa.clientHeight
    const dpr = window.devicePixelRatio || 1
    canvas.width = Math.round(w * dpr)
    canvas.height = Math.round(h * dpr)
    canvas.style.width = `${w}px`
    canvas.style.height = `${h}px`
    const g = canvas.getContext('2d')!
    g.setTransform(dpr, 0, 0, dpr, 0, 0)
    g.clearRect(0, 0, w, h)
    const sel = selecionado && 'topo' in selecionado ? selecionado.topo : selecionado?.id
    const estilo = getComputedStyle(document.documentElement)
    retangulos.forEach((r) => {
      const x = r.x + 3, y = r.y + 3, rw = r.w - 6, rh = r.h - 6
      if (rw <= 1 || rh <= 1) return
      const cat = r.id === OUTROS ? 'outros' : r.categoria
      g.globalAlpha = foco && cat !== foco ? 0.2 : 1
      g.fillStyle = corCategoriaResolvida(cat, estilo)
      arred(g, x, y, rw, rh, 10)
      g.fill()
      const angulo = texturaDe(cat, texturas)
      if (angulo) {
        g.save()
        g.clip()
        hachura(g, x, y, rw, rh, angulo)
        g.restore()
        arred(g, x, y, rw, rh, 10)
      }
      if (r.id === sel) {
        g.lineWidth = 3
        g.strokeStyle = '#ffffff'
        g.stroke()
      }
      if (rw > 90 && rh > 44) {
        const nome = r.id === OUTROS ? 'Itens menores' : amigavel(r.nome, no === 0).nome
        g.fillStyle = 'rgba(10, 11, 16, 0.92)'
        g.font = '600 14px Manrope, "Segoe UI", sans-serif'
        const max = Math.floor((rw - 20) / 7.5)
        g.fillText(nome.length > max ? nome.slice(0, max - 1) + '…' : nome, x + 12, y + 24)
        g.font = '500 12px "IBM Plex Sans", "Segoe UI", sans-serif'
        g.fillStyle = 'rgba(10, 11, 16, 0.7)'
        g.fillText(tamanho(r.alocado), x + 12, y + 42)
      }
      g.globalAlpha = 1
    })
  }

  /** Linhas tom sobre tom a 45° ("/"), 135° ("\\") ou as duas, dentro do retângulo. */
  function hachura(g: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, t: Textura) {
    g.strokeStyle = 'rgba(10, 11, 16, 0.4)'
    g.lineWidth = 2
    g.beginPath()
    for (let d = -h; d < w; d += 9) {
      if (t !== 135) { g.moveTo(x + d, y + h); g.lineTo(x + d + h, y) }
      if (t !== 45) { g.moveTo(x + d, y); g.lineTo(x + d + h, y + h) }
    }
    g.stroke()
  }

  /** Categorias presentes no mapa atual, com o espaço de cada uma. */
  const legendaMapa = $derived.by(() => {
    const soma = new Map<string, number>()
    for (const r of retangulos) if (r.id !== OUTROS) soma.set(r.categoria, (soma.get(r.categoria) ?? 0) + r.alocado)
    return ORDEM_CATEGORIAS.filter((c) => soma.has(c)).map((c) => ({ c, bytes: soma.get(c)! }))
  })

  function alternarTexturas() {
    texturas = !texturas
    localStorage.setItem('ida-texturas', texturas ? '1' : '0')
  }

  /** Amostra da legenda: a cor e, com texturas ligadas, as mesmas linhas do mapa. */
  function amostra(c: string) {
    const t = texturaDe(c, texturas)
    const raia = (graus: string) => `repeating-linear-gradient(${graus}, rgba(10,11,16,.45) 0 2px, transparent 2px 5px)`
    const linhas = !t ? '' : `;background-image:${t === 45 ? raia('-45deg') : t === 135 ? raia('45deg') : `${raia('-45deg')},${raia('45deg')}`}`
    return `background-color:${corCategoria(c)}${linhas}`
  }

  /** Abre o Explorador buscando as pastas de uma categoria. */
  async function verCategoria(c: Categoria) {
    await abrir(0)
    busca = ''
    tipo = 'pastas'
    minimo = 0
    categoriaBusca = c
    await buscar()
  }

  async function acompanharDuplicados() {
    try {
      dup = await api.duplicadosEstado()
    } catch (e) {
      erro = String(e)
      return
    }
    if (dup.fase === 'procurando') setTimeout(acompanharDuplicados, 500)
    else if (dup.fase === 'pronto') anunciar(dup.quantos_grupos ? `${dup.quantos_grupos} grupos de arquivos iguais` : 'Nenhum arquivo duplicado')
  }

  async function procurarDuplicados() {
    try {
      await api.duplicadosIniciar()
      acompanharDuplicados()
    } catch (e) {
      erro = String(e)
    }
  }

  /** Relatório (ADR 0014): montado aqui, salvo pelo WebView2 em Downloads. */
  async function gerarRelatorio(formato: 'html' | 'csv') {
    if (!unidade) return
    relatorioAviso = 'Preparando…'
    try {
      const [rs, al, mu] = await Promise.all([
        resumo ? Promise.resolve(resumo) : api.resumo().catch(() => null),
        listaAlertas ? Promise.resolve(listaAlertas) : api.alertas(),
        mudancas ? Promise.resolve(mudancas) : api.mudancas().catch(() => null),
      ])
      listaAlertas = al
      const quando = new Date()
      const d = {
        unidade: `${unidade.letra}:`, rotulo: unidade.rotulo, total: unidade.total, livre: unidade.livre, quando,
        resumo: rs, alertas: al, textoAlerta, mudancas: mu, duplicados: dup, ordem: ORDEM_CATEGORIAS, caminhosCompletos,
      }
      const carimbo = `${quando.getFullYear()}-${String(quando.getMonth() + 1).padStart(2, '0')}-${String(quando.getDate()).padStart(2, '0')}`
      const antes = (await api.ultimoDownload()).seq
      if (formato === 'html') baixar(`relatorio-${unidade.letra}-${carimbo}.html`, montarHtml(d), 'text/html;charset=utf-8')
      else baixar(`relatorio-${unidade.letra}-${carimbo}.csv`, montarCsv(d), 'text/csv;charset=utf-8')
      // O WebView2 avisa o núcleo quando termina de salvar.
      for (let i = 0; i < 40; i++) {
        await new Promise((r) => setTimeout(r, 250))
        const u = await api.ultimoDownload()
        if (u.seq !== antes) {
          relatorioAviso = u.ok ? `Salvo na pasta Downloads: ${u.arquivo}` : 'O download não terminou.'
          anunciar(relatorioAviso)
          return
        }
      }
      relatorioAviso = 'Enviado para a pasta Downloads.'
    } catch (e) {
      relatorioAviso = String(e)
    }
  }

  /** Põe ou tira um item do plano (tecla A no Explorador). */
  async function alternarPlano(no: number, nome: string) {
    try {
      plano = await api.planoAlternar(no)
      simulacao = null
      anunciar(plano.includes(no) ? `${nome} no plano (simulação)` : `${nome} fora do plano`)
    } catch (e) {
      erro = String(e)
    }
  }

  async function esvaziarLixeira(letra: string) {
    confirmarLixeira = null
    esvaziando = letra
    try {
      const saiu = await api.lixeiraEsvaziar(letra)
      avisoLixeira = `Lixeira de ${letra}: esvaziada (${tamanho(saiu)}).`
      anunciar(avisoLixeira)
      ;[listaLixeiras, historicoOps] = await Promise.all([api.lixeiras(), api.operacoesHistorico().catch(() => historicoOps)])
    } catch (e) {
      avisoLixeira = String(e)
    } finally {
      esvaziando = null
    }
  }

  async function acompanharComponentes() {
    try {
      comp = await api.componentesEstado()
    } catch {
      return
    }
    if (comp.fase === 'limpando' && tela === 'plano') setTimeout(acompanharComponentes, 2000)
    else if (comp.fase === 'pronto') historicoOps = await api.operacoesHistorico().catch(() => historicoOps)
  }

  async function limparComponentes() {
    try {
      await api.componentesLimpar()
      acompanharComponentes()
    } catch (e) {
      erro = String(e)
    }
  }

  async function permitirExecutar(sim: boolean) {
    try {
      permitido = await api.operacoesPermitir(sim)
      confirmando = false
    } catch (e) {
      erro = String(e)
    }
  }

  /** Executa de verdade (depois da confirmação): só o que a simulação aprovou. */
  async function executarPlano() {
    confirmando = false
    executando = true
    try {
      execucao = await api.planoExecutar()
      const feitos = execucao.filter((x) => x.feito)
      anunciar(`${feitos.length} itens na Lixeira; ${execucao.length - feitos.length} pulados`)
      simulacao = null
      ;[plano, historicoOps] = await Promise.all([api.planoItens(), api.operacoesHistorico().catch(() => historicoOps)])
    } catch (e) {
      erro = String(e)
    } finally {
      executando = false
    }
  }

  async function simularPlano() {
    simulando = true
    execucao = null
    try {
      simulacao = await api.planoSimular()
      const ok = simulacao.filter((r) => r.ok)
      anunciar(`${ok.length} de ${simulacao.length} itens passariam; ${tamanho(ok.reduce((t, r) => t + r.ganho, 0))} voltariam`)
    } catch (e) {
      erro = String(e)
    } finally {
      simulando = false
    }
  }

  async function acompanharCopia() {
    try {
      copia = await api.transferenciaEstado()
    } catch {
      return
    }
    if (copia.fase === 'copiando') setTimeout(acompanharCopia, 700)
    else if (copia.fase === 'pronto') anunciar('Cópia conferida')
  }

  async function copiarJogo(no: number, letra: string) {
    confirmarCopia = null
    try {
      await api.transferenciaCopiar(no, letra)
      acompanharCopia()
    } catch (e) {
      erro = String(e)
    }
  }

  async function mostrarTransferencias() {
    tela = 'transferencias'
    permitido = await api.operacoesEstado().catch(() => false)
    acompanharCopia()
    api.pastasConhecidas().then((p) => (pastasWin = p)).catch(() => {})
    if (listaTransf) return
    try {
      listaTransf = await api.transferencias()
    } catch (e) {
      erro = String(e)
      listaTransf = []
    }
  }

  const FLUXO: Record<string, string> = {
    oficial: 'O launcher move: caminho oficial',
    reinstalar: 'Sem "mover" no launcher: reinstalar na outra unidade',
    localizar: 'Reinstalar, ou copiar e "localizar" no launcher',
    copia: 'Sem launcher',
  }

  async function mostrarPlano() {
    tela = 'plano'
    confirmando = false
    ;[permitido, historicoOps] = await Promise.all([api.operacoesEstado().catch(() => false), api.operacoesHistorico().catch(() => [])])
    api.lixeiras().then((l) => (listaLixeiras = l)).catch(() => {})
    acompanharComponentes()
    plano = await api.planoItens().catch(() => plano)
    if (plano.length && !simulacao) simularPlano()
  }

  /** Nomes dos validadores do ADR 0015. */
  const VALIDADOR: Record<number, string> = {
    1: 'Mesmo item da análise', 2: 'Caminho sem junções nem links', 3: 'Não protegido', 4: 'Fora da nuvem',
    6: 'Cabe na Lixeira', 7: 'Não repetido no plano', 8: 'Espaço que de fato volta',
  }

  async function mostrarDiagnostico() {
    tela = 'diagnostico'
    acompanharDuplicados()
    if (listaAlertas) return
    try {
      listaAlertas = await api.alertas()
      anunciar(listaAlertas.length ? `${listaAlertas.length} alertas` : 'Nenhum alerta')
    } catch (e) {
      erro = String(e)
    }
  }

  /** Título e explicação de um alerta: sempre o número e a referência. */
  function textoAlerta(a: Alerta): { titulo: string; texto: string } {
    const nome = a.pasta.split('\\').pop() || a.pasta
    const ref = a.referencia ?? 0
    switch (a.tipo) {
      case 'maior-que-declarado':
        return {
          titulo: `${a.rotulo}: ${tamanho(a.medido)} medidos; o ${a.fonte} declara ${tamanho(ref)}`,
          texto: `${tamanho(a.medido - ref)} a mais que o launcher informa. Costuma ser mods, gravações, capturas de tela ou arquivos de versões antigas dentro da pasta do jogo.`,
        }
      case 'acima-do-esperado':
        return {
          titulo: `${nome}: ${tamanho(a.medido)}; o típico vai até ${tamanho(ref)}`,
          texto: `${a.rotulo}. Faixa típica da ${a.fonte} do pacote de regras; o alerta só aparece 25% acima dela. Pastas do Windows dividem arquivos com outras (hard links), então a Limpeza de Disco do Windows é quem mostra o que de fato pode ser liberado.`,
        }
      case 'crescimento-rapido':
        return {
          titulo: `A unidade cresceu ${tamanho(a.medido)} em ${a.dias ?? 7} dias`,
          texto: `Nas semanas anteriores, o normal desta unidade era ${tamanho(ref)} por semana (histórico das análises). O Painel mostra o que mudou desde a última análise.`,
        }
      case 'dados-sem-dono':
        return {
          titulo: `${nome}: ${tamanho(a.medido)} em dados de programas`,
          texto: 'Nenhum programa instalado, jogo ou regra reconhece esta pasta. Pode ser de um programa desinstalado, de um programa portátil ou de algo que o app ainda não conhece: confira antes de qualquer decisão.',
        }
      case 'arquivo-antigo':
        return {
          titulo: `${a.rotulo}: ${tamanho(a.medido)}, sem alteração há ${Math.floor((a.dias ?? 0) / 365)} anos`,
          texto: 'Pela data de modificação do arquivo (a data do último acesso não é usada: o Windows não a mantém por padrão).',
        }
    }
  }

  async function mostrarApps() {
    tela = 'aplicativos'
    if (listaApps) return
    try {
      listaApps = await api.aplicativos()
      anunciar(`${listaApps.length} aplicativos`)
    } catch (e) {
      erro = String(e)
    }
  }

  const nomeBloco = (b: Bloco) => b.dono ?? b.pasta.split('\\').pop() ?? b.pasta

  /** Observações do Painel: só fatos medidos, nenhuma ação sugerida. */
  type Dica = { titulo: string; texto: string; bloco?: Bloco; categoria?: Categoria; no?: number }
  const dicas = $derived.by((): Dica[] => {
    if (!resumo) return []
    const r = resumo
    const out: Dica[] = []
    const de = (c: Categoria) => r.categorias.find(([k]) => k === c)?.[1] ?? 0
    const maior = (c: Categoria) => r.blocos.find((b) => b.categoria === c)
    const GB = 1e9
    const jogos = de('jogo')
    if (jogos >= GB) {
      const agora = Date.now() / 1000
      const parado = (listaJogos ?? [])
        .filter((j) => j.tipo === 'jogo' && j.no !== null && j.tamanho_indice !== null && j.ultimo_uso && agora - j.ultimo_uso > 90 * 86400)
        .sort((a, b) => (b.tamanho_indice ?? 0) - (a.tamanho_indice ?? 0))[0]
      out.push({
        titulo: `Jogos ocupam ${tamanho(jogos)}`,
        texto: parado
          ? `O maior que não é aberto há mais de 3 meses é ${parado.nome} (${tamanho(parado.tamanho_indice ?? 0)}), jogado pela última vez ${desde(parado.ultimo_uso)}, segundo o ${parado.launcher}.`
          : `${pctTxt(jogos, r.total)} do espaço usado desta unidade.`,
        categoria: 'jogo',
      })
    }
    for (const [c, nome] of [['cache', 'Caches e temporários'], ['desenvolvimento', 'Desenvolvimento']] as const) {
      const v = de(c)
      const b = maior(c)
      if (v >= GB && b) out.push({ titulo: `${nome}: ${tamanho(v)}`, texto: `O maior é ${nomeBloco(b)} (${tamanho(b.tamanho)}): ${b.oque.replace(/\.$/, '')}.`, bloco: b })
    }
    if (r.lixeira && r.lixeira[1] >= GB / 2) {
      out.push({ titulo: `A Lixeira guarda ${tamanho(r.lixeira[1])}`, texto: 'Arquivos apagados continuam ocupando espaço até a Lixeira ser esvaziada.', no: r.lixeira[0] })
    }
    const desc = de('desconhecido')
    if (desc >= 5 * GB && desc / r.total > 0.25) {
      out.push({ titulo: `${tamanho(desc)} sem identificação`, texto: `${pctTxt(desc, r.total)} do espaço é de itens que nenhum provedor ou regra reconheceu. Você pode marcar jogos com a tecla J no Explorador.`, categoria: 'desconhecido' })
    }
    return out
  })

  $effect(() => {
    void selecionado
    void foco
    void texturas
    pintar()
  })

  // "Por que essa classificação?": segue o item selecionado enquanto aberto.
  $effect(() => {
    const id = selecionado?.id
    if (!explicar || id === undefined) {
      explicacao = null
      return
    }
    let vivo = true
    api.porque(id).then((p) => { if (vivo) explicacao = p }).catch((e) => (erro = String(e)))
    return () => { vivo = false }
  })

  function sob(ev: MouseEvent) {
    const b = canvas!.getBoundingClientRect()
    const x = ev.clientX - b.left, y = ev.clientY - b.top
    return { r: retangulos.find((t) => x >= t.x && x < t.x + t.w && y >= t.y && y < t.y + t.h), x, y }
  }

  function moverTreemap(ev: MouseEvent) {
    const { r, x, y } = sob(ev)
    dica = r
      ? { x, y, nome: r.id === OUTROS ? 'Itens menores' : amigavel(r.nome, no === 0).nome, tam: tamanho(r.alocado), cat: r.id === OUTROS ? '' : CATEGORIA[r.categoria] }
      : null
  }

  async function cliqueTreemap(ev: MouseEvent) {
    const { r } = sob(ev)
    if (!r || r.id === OUTROS) return
    if (r.tem_filhos) return abrir(r.id)
    if (emBusca) await abrir(no)
    const est = await api.arvore(no, ordem, r.id)
    if (est.posicao !== null) selecionar(est.posicao)
  }

  const pct = (v: number, t: number) => (t > 0 ? (v / t) * 100 : 0)
  const pctTxt = (v: number, t: number) => {
    const p = pct(v, t)
    return p >= 10 ? `${Math.round(p)}%` : p >= 0.1 ? `${p.toFixed(1).replace('.', ',')}%` : '<0,1%'
  }

  let espera: ReturnType<typeof setTimeout> | undefined
  function aoRedimensionar() {
    clearTimeout(espera)
    espera = setTimeout(desenhar, 150)
  }
</script>

<svelte:window onresize={aoRedimensionar} onkeydown={atalhos} />

{#snippet icone(tipo: 'pasta' | 'arquivo' | 'painel' | 'explorar' | 'disco' | 'jogo' | 'app' | 'diagnostico' | 'plano' | 'transferir')}
  <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
    {#if tipo === 'pasta'}<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
    {:else if tipo === 'arquivo'}<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" /><path d="M14 3v5h5" />
    {:else if tipo === 'jogo'}<path d="M6 11h4M8 9v4M15 12h.01M18 10h.01" /><path d="M17.3 5H6.7a4 4 0 0 0-4 3.6l-.6 5.7A2.5 2.5 0 0 0 6.3 17l2.2-2.2h7l2.2 2.2a2.5 2.5 0 0 0 4.2-2.7l-.6-5.7A4 4 0 0 0 17.3 5z" />
    {:else if tipo === 'transferir'}<path d="M4 8h13l-3-3M20 16H7l3 3" />
    {:else if tipo === 'plano'}<path d="M9 5h10M9 12h10M9 19h10" /><path d="m4 5 1 1 2-2M4 12l1 1 2-2M4 19l1 1 2-2" />
    {:else if tipo === 'diagnostico'}<path d="M3 12h4l2-6 4 12 2-6h6" />
    {:else if tipo === 'app'}<rect x="3" y="3" width="8" height="8" rx="2" /><rect x="13" y="3" width="8" height="8" rx="2" /><rect x="3" y="13" width="8" height="8" rx="2" /><path d="M17 13v8M13 17h8" />
    {:else if tipo === 'disco'}<rect x="3" y="6" width="18" height="12" rx="3" /><path d="M7 14h.01M11 14h6" />
    {:else if tipo === 'painel'}<rect x="3" y="3" width="7" height="9" rx="2" /><rect x="14" y="3" width="7" height="5" rx="2" /><rect x="14" y="12" width="7" height="9" rx="2" /><rect x="3" y="16" width="7" height="5" rx="2" />
    {:else}<rect x="3" y="3" width="18" height="18" rx="2" /><path d="M3 12h18M12 3v18" />{/if}
  </svg>
{/snippet}

<div class="app">
  <aside class="trilho">
    <div class="marca"><img class="logo" src={logo} alt="" />Intelligent<br />Disk Analyzer</div>

    {#if pronto}
      <nav class="menu" aria-label="Seções">
        <button class:ativo={tela === 'painel'} aria-current={tela === 'painel' ? 'page' : undefined} onclick={() => (tela = 'painel')}>{@render icone('painel')} Painel</button>
        <button class:ativo={tela === 'explorador'} aria-current={tela === 'explorador' ? 'page' : undefined} onclick={() => abrir(no)}>{@render icone('explorar')} Explorador</button>
        <button class:ativo={tela === 'jogos'} aria-current={tela === 'jogos' ? 'page' : undefined} onclick={mostrarJogos}>{@render icone('jogo')} Jogos</button>
        <button class:ativo={tela === 'aplicativos'} aria-current={tela === 'aplicativos' ? 'page' : undefined} onclick={mostrarApps}>{@render icone('app')} Aplicativos</button>
        <button class:ativo={tela === 'diagnostico'} aria-current={tela === 'diagnostico' ? 'page' : undefined} onclick={mostrarDiagnostico}>{@render icone('diagnostico')} Diagnóstico</button>
        <button class:ativo={tela === 'transferencias'} aria-current={tela === 'transferencias' ? 'page' : undefined} onclick={mostrarTransferencias}>{@render icone('transferir')} Transferências</button>
        <button class:ativo={tela === 'plano'} aria-current={tela === 'plano' ? 'page' : undefined} onclick={mostrarPlano}>{@render icone('plano')} Plano{plano.length ? ` (${plano.length})` : ''}</button>
      </nav>
    {:else}
      <nav class="menu" aria-label="Seções">
        <button class:ativo={tela === 'jogos'} aria-current={tela === 'jogos' ? 'page' : undefined} onclick={mostrarJogos}>{@render icone('jogo')} Jogos</button>
      </nav>
    {/if}

    <h2 class="rotulo-secao">Unidades</h2>
    {#if podeRapida}
      <label class="rapida" class:off={podeRapida.modo === 'indisponivel'}>
        <input type="checkbox" role="switch" bind:checked={rapida} disabled={analisando || podeRapida.modo === 'indisponivel'}
          aria-describedby="rapida-dica" />
        <span class="chave" aria-hidden="true"></span>
        <span>Análise rápida (MFT)</span>
      </label>
      <p class="rapida-dica" id="rapida-dica">
        {#if podeRapida.modo === 'elevado'}Lê a tabela de arquivos do NTFS direto: o app está como administrador.
        {:else if podeRapida.modo === 'broker'}Lê a tabela de arquivos do NTFS. O Windows vai pedir permissão de administrador.
        {:else}Indisponível: {podeRapida.motivo}.{/if}
      </p>
    {/if}
    {#each unidades as u (u.letra)}
      <button class="unidade" class:atual={unidade?.letra === u.letra} disabled={analisando} onclick={() => analisar(u)}
        aria-label={`Analisar ${u.letra}: ${u.rotulo || 'Disco local'}`}>
        <div class="u-topo">
          <span class="u-letra">{u.letra}:</span>
          <span class="u-rotulo">{u.rotulo || 'Disco local'}</span>
          <span class="selo">{u.midia}</span>
        </div>
        <div class="barra" aria-hidden="true"><div style={`width:${pct(u.total - u.livre, u.total)}%`}></div></div>
        <div class="u-numeros num">{tamanho(u.livre)} livres de {tamanho(u.total)}</div>
      </button>
      {#if ultimas[u.letra] && !(progresso?.salva_em && unidade?.letra === u.letra)}
        <button class="ultima" disabled={analisando} onclick={() => abrirSalva(u)}
          title="Abre na hora a última análise salva desta unidade. Para ver o estado atual, clique na unidade acima.">
          Abrir análise de {haQuanto(ultimas[u.letra])}
        </button>
      {/if}
    {/each}
  </aside>

  <main>
    {#if erro}<div class="aviso" role="alert">{erro}</div>{/if}

    {#if !analisando && TITULOS[tela] && (pronto || tela === 'jogos')}<h1 class="sr">{TITULOS[tela]}</h1>{/if}
    {#if analisando && progresso}
      <section class="centro">
        <div class="pulso" aria-hidden="true"></div>
        <h1>Analisando {unidade?.rotulo || 'Disco local'} ({unidade?.letra}:)</h1>
        {#if emRapida && progresso.entradas === 0}
          <p class="num">{podeRapida?.modo === 'broker' ? 'Aguardando a permissão de administrador e lendo a tabela de arquivos' : 'Lendo a tabela de arquivos'} · {progresso.segundos.toFixed(1)} s</p>
        {:else}
          {@const usado = unidade ? unidade.total - unidade.livre : 0}
          {@const p = usado > 0 ? Math.min(0.99, progresso.bytes / usado) : 0}
          {@const resta = p > 0.05 && progresso.segundos > 3 ? (progresso.segundos * (1 - p)) / p : null}
          <div class="progresso" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(p * 100)} aria-label="Andamento da análise">
            <div style={`width:${p * 100}%`}></div>
          </div>
          <p class="num">
            {Math.round(p * 100)}% · {numero(progresso.entradas)} itens · {tamanho(progresso.bytes)} · {progresso.segundos.toFixed(0)} s{resta !== null ? ` · faltam ~${resta < 60 ? `${Math.ceil(resta)} s` : `${Math.ceil(resta / 60)} min`}` : ''}
          </p>
          {#if unidade?.midia === 'HD' && !emRapida}
            <p class="dica-hd">Em HD, a primeira leitura é lenta porque o disco precisa buscar cada pasta. Abrindo o app como administrador, a análise rápida (MFT) lê o mesmo disco cerca de 10 vezes mais rápido.</p>
          {/if}
        {/if}
        <button class="secundario" onclick={() => api.cancelar()}>Cancelar</button>
      </section>
    {:else if tela === 'jogos'}
      <div class="painel">
        <section class="cartao">
          <h2>Jogos</h2>
          {#if listaJogos === null}
            <p class="soma">Procurando nos launchers…</p>
          {:else if soJogos.length === 0}
            <p class="soma">Nenhum jogo encontrado no Steam, Epic Games, GOG ou Xbox deste computador.</p>
          {:else}
            {@const medidos = soJogos.filter((j) => j.tamanho_indice !== null)}
            <p class="soma num">
              {soJogos.length} {soJogos.length === 1 ? 'jogo' : 'jogos'}
              {#if medidos.length}· {tamanho(medidos.reduce((s, j) => s + (j.tamanho_indice ?? 0) + j.extras, 0))} medidos na unidade analisada{/if}
              {#if medidos.length < soJogos.length}· {soJogos.length - medidos.length} em outra unidade (tamanho segundo o launcher){/if}
            </p>
          {/if}
        </section>
        {#if soJogos.length}
          <section class="grade">
            {#each soJogos as j, i (`${i}:${j.launcher}:${j.pasta}`)}
              {@const quando = desde(j.ultimo_uso)}
              <div class="bloco jogo">
                <span class="bloco-icone" style={`color:${CORES[i % CORES.length]}`}>{@render icone('jogo')}</span>
                <span class="bloco-nome">{j.nome}</span>
                <span class="bloco-dica">{j.launcher}{j.via ? ` · ${j.via.split(' (')[0]}` : ''}{quando ? ` · ${quando}` : ''}{j.confianca !== 'alta' ? ' · confiança média' : ''}</span>
                {#if j.tamanho_indice !== null}
                  <span class="bloco-tam num">{tamanho(j.tamanho_indice)}</span>
                  {#if j.extras > 0}<span class="bloco-pct num">+ {tamanho(j.extras)} de mods e caches</span>{/if}
                {:else if j.tamanho_declarado}
                  <span class="bloco-tam num">{tamanho(j.tamanho_declarado)} <small>segundo o {j.launcher}</small></span>
                {:else}
                  <span class="bloco-tam num"><small>tamanho desconhecido</small></span>
                {/if}
                {#if j.mods.length}
                  {@const fora = [...new Set(j.mods.filter((m) => m.pasta[0]?.toUpperCase() !== j.pasta[0]?.toUpperCase()).map((m) => m.pasta.slice(0, 2).toUpperCase()))]}
                  {@const medidos = j.mods.filter((m) => m.tamanho !== null)}
                  <span class="bloco-pct num" title={j.mods.map((m) => `${m.oque}: ${m.pasta}${m.salva_em ? ` (análise salva ${haQuanto(m.salva_em)})` : ''}`).join('\n')}>
                    Mods: {j.mods.length} {j.mods.length === 1 ? 'pasta' : 'pastas'}{medidos.length ? ` · ${tamanho(medidos.reduce((t, m) => t + (m.tamanho ?? 0), 0))}` : ''}{fora.length ? ` · em ${fora.join(' e ')}` : ''}
                  </span>
                {/if}
                {#if j.saves.length}
                  {@const medidos = j.saves.filter((x) => x.tamanho !== null)}
                  <span class="bloco-pct num" title={j.saves.map((x) => x.pasta).join('\n')}>
                    Saves: {j.saves.length} {j.saves.length === 1 ? 'pasta' : 'pastas'}{medidos.length ? ` · ${tamanho(medidos.reduce((t, x) => t + (x.tamanho ?? 0), 0))}` : ''}
                  </span>
                {/if}
                <span class="l-tecnico" title={j.pasta}>{j.pasta}</span>
                {#if j.no !== null && j.pai !== null}
                  <button class="secundario abrir" onclick={() => abrir(j.pai!, true, j.no!)}>Abrir no Explorador</button>
                {/if}
              </div>
            {/each}
          </section>
        {/if}
        {#if outrosDosLaunchers.length}
          <section class="cartao">
            <h2>Também instalado pelos launchers</h2>
            <ul class="arquivos">
              {#each outrosDosLaunchers as j, i (`${i}:${j.launcher}:${j.pasta}`)}
                <li><div class="linha-simples"><span class="l-nome"><span class="l-titulo">{j.nome}</span><span class="l-tecnico">{j.launcher} · {j.tipo === 'compartilhado' ? 'componentes usados por vários jogos' : 'aplicativo'}</span></span>
                  <strong class="num">{j.tamanho_indice !== null ? tamanho(j.tamanho_indice) : j.tamanho_declarado ? tamanho(j.tamanho_declarado) : ''}</strong></div></li>
              {/each}
            </ul>
          </section>
        {/if}
      </div>
    {:else if pronto && tela === 'transferencias'}
      <div class="painel">
        <section class="cartao">
          <h2>Transferências</h2>
          <p class="soma">Jogos de 1 GB ou mais desta unidade, as unidades onde caberiam (com 10% de folga, em NTFS e fixas) e o caminho oficial de cada launcher. Quem move é o launcher. Para jogos sem launcher e de launchers que localizam uma pasta (GOG, Battle.net, EA), o app pode copiar e conferir cada arquivo, com a execução ligada na tela Plano.</p>
        </section>
        {#if copia && copia.fase !== 'parado'}
          <section class="cartao">
            <h2>Cópia verificada</h2>
            {#if copia.fase === 'copiando'}
              <p class="soma num">Copiando e conferindo {copia.origem} → {copia.destino}: {tamanho(copia.feitos)} de {tamanho(copia.total)} · {numero(copia.arquivos)} arquivos conferidos</p>
              <div class="barra" role="progressbar" aria-label="Cópia verificada" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(pct(copia.feitos, copia.total))}><span style={`width:${pct(copia.feitos, copia.total)}%`}></span></div>
              <div class="botoes"><button class="secundario" onclick={() => api.transferenciaCancelar()}>Cancelar (o que foi copiado é apagado)</button></div>
            {:else if copia.fase === 'pronto'}
              <p class="soma">Cópia pronta e conferida em <span class="l-tecnico">{copia.destino}</span> ({numero(copia.arquivos)} arquivos, {tamanho(copia.total)}).</p>
              {#if copia.origem_na_lixeira}
                <p class="sutil">A pasta original foi para a Lixeira (dá para restaurar). Agora aponte o launcher para a pasta nova ("Localizar" ou "Importar pasta") e abra o jogo para conferir.</p>
              {:else}
                <p class="sutil">A pasta original ficou em <span class="l-tecnico">{copia.origem}</span>: {copia.motivo}. Aponte o launcher para a pasta nova, abra o jogo para conferir e só então apague a original pelo Explorador.</p>
              {/if}
            {:else}
              <p class="soma">A cópia não terminou: {copia.motivo}. O que ela tinha criado no destino foi apagado; a origem não foi tocada.</p>
            {/if}
          </section>
        {/if}
        {#if listaTransf === null}
          <section class="cartao"><p class="soma">Calculando…</p></section>
        {:else if listaTransf.length === 0}
          <section class="cartao"><p class="soma">Nenhum jogo de 1 GB ou mais nesta análise.</p></section>
        {:else}
          {#each listaTransf as t (t.no)}
            {@const servem = t.destinos.filter((d) => d.cabe)}
            <section class="cartao transf">
              <div class="transf-topo">
                <div><h3>{t.nome}</h3><span class="bloco-dica">{t.launcher} · {FLUXO[t.fluxo]}</span></div>
                <strong class="num">{tamanho(t.tamanho)}</strong>
              </div>
              <ul class="destinos">
                {#each t.destinos as d (d.letra)}
                  <li class:nao={!d.cabe}><span aria-hidden="true">{d.cabe ? '✓' : '✕'}</span> {d.letra}: · {tamanho(d.livre)} livres · {d.midia}{d.nota ? ` · ${d.nota}` : ''}</li>
                {:else}
                  <li class="nao">Nenhuma outra unidade.</li>
                {/each}
              </ul>
              {#if servem.length}
                <ol class="passos">
                  {#each t.passos as p, i (i)}<li>{p}</li>{/each}
                </ol>
                {#if (t.fluxo === 'copia' || t.fluxo === 'localizar') && permitido && copia?.fase !== 'copiando'}
                  {#if confirmarCopia && confirmarCopia[0] === t.no}
                    <div class="confirmar" role="alertdialog" aria-label="Confirmar a cópia verificada">
                      <p><strong>Copiar {t.nome} ({tamanho(t.tamanho)}) para {confirmarCopia[1]}:\Jogos, conferir cada arquivo e mandar a pasta original para a Lixeira?</strong></p>
                      <p class="sutil">Se a cópia falhar ou for cancelada, o que ela criou é apagado e a origem não é tocada. Se a original não couber na Lixeira, ela fica no lugar.</p>
                      <div class="botoes">
                        <button class="primario" onclick={() => copiarJogo(t.no, confirmarCopia![1])}>Copiar e conferir</button>
                        <button class="secundario" onclick={() => (confirmarCopia = null)}>Cancelar</button>
                      </div>
                    </div>
                  {:else}
                    <div class="botoes">
                      {#each servem as d (d.letra)}
                        <button class="secundario" onclick={() => (confirmarCopia = [t.no, d.letra])}>Copiar para {d.letra}: e conferir…</button>
                      {/each}
                    </div>
                  {/if}
                {/if}
              {:else}
                <p class="sutil">Nenhuma outra unidade comporta este jogo agora.</p>
              {/if}
              <div class="botoes"><span class="l-tecnico" title={t.pasta}>{t.pasta}</span>{#if t.pai !== null}<button class="link" onclick={() => abrir(t.pai!, true, t.no)}>Ver no Explorador</button>{/if}</div>
            </section>
          {/each}
        {/if}
        {#if pastasWin.length}
          <section class="cartao transf">
            <h2>Pastas do Windows</h2>
            <p class="soma">O próprio Windows muda estas pastas de unidade e atualiza tudo o que aponta para elas.</p>
            <ul class="destinos">
              {#each pastasWin as p (p.nome)}
                {@const servem = p.destinos.filter((d) => d.cabe)}
                <li class="linha-lixeira"><span><strong>{p.nome}</strong> · <span class="l-tecnico">{p.caminho}</span></span>
                  <span class="num">{p.tamanho !== null ? tamanho(p.tamanho) : 'em outra unidade'}{servem.length ? ` · cabe em ${servem.map((d) => d.letra + ':').join(', ')}` : ''}</span></li>
              {/each}
            </ul>
            <ol class="passos">
              {#each pastasWin[0].passos as passo, i (i)}<li>{passo}</li>{/each}
            </ol>
          </section>
        {/if}
      </div>
    {:else if pronto && tela === 'plano'}
      <div class="painel">
        <section class="cartao aviso-simulacao">
          <h2>Plano de operações</h2>
          <p class="soma">Primeiro a simulação: os validadores conferem cada item no disco agora e dizem quanto espaço de fato voltaria. Nada é alterado até você ligar a execução abaixo e confirmar. Executar só <strong>move para a Lixeira</strong>, de onde dá para restaurar; o que mudou desde a simulação fica onde está.</p>
          <p class="sutil">Para incluir itens: botão "Ao plano" nos detalhes do Explorador (tecla A) ou nos duplicados do Diagnóstico.</p>
        </section>
        {#if plano.length === 0}
          <section class="cartao"><p class="soma">O plano está vazio.</p></section>
        {:else}
          <section class="cartao">
            {#if simulacao}
              {@const ok = simulacao.filter((r) => r.ok)}
              <p class="soma num">{ok.length} de {simulacao.length} {simulacao.length === 1 ? 'item passaria' : 'itens passariam'} · voltariam {tamanho(ok.reduce((t, r) => t + r.ganho, 0))}{simulacao.length > ok.length ? ` · ${simulacao.length - ok.length} ${simulacao.length - ok.length === 1 ? 'recusado' : 'recusados'} (veja o motivo em cada um)` : ''}</p>
              <ul class="simulacao">
                {#each simulacao as r (r.no)}
                  {@const passaram = r.checagens.filter((c) => c.ok).length}
                  <li class:recusado={!r.ok}>
                    <div class="sim-topo">
                      <span class="sim-estado">{r.ok ? '✓ passaria' : '✕ recusado'}</span>
                      <span class="l-tecnico" title={r.pasta}>{r.pasta}</span>
                      <strong class="num">{r.ok ? tamanho(r.ganho) : '—'}</strong>
                      <span class="dup-acoes">
                        {#if r.pai !== null}<button class="link" onclick={() => abrir(r.pai!, true, r.no)}>Ver</button>{/if}
                        <button class="link" onclick={() => alternarPlano(r.no, r.pasta)}>Tirar</button>
                      </span>
                    </div>
                    <ul class="validadores">
                      {#each r.checagens.filter((c) => !c.ok || c.nota) as c (c.n)}
                        <li class:falhou={!c.ok}><span aria-hidden="true">{c.ok ? '✓' : '✕'}</span> {VALIDADOR[c.n] ?? `Validador ${c.n}`}{c.nota ? `: ${c.nota}` : ''}</li>
                      {/each}
                      <li title={r.checagens.map((c) => `${c.ok ? '✓' : '✕'} ${VALIDADOR[c.n] ?? c.n}`).join('\n')}>{passaram} de {r.checagens.length} validadores passaram</li>
                    </ul>
                  </li>
                {/each}
              </ul>
            {:else}
              <p class="soma">{plano.length} {plano.length === 1 ? 'item' : 'itens'} no plano.</p>
            {/if}
            <div class="botoes">
              <button class={permitido && aprovados.length ? 'secundario' : 'primario'} onclick={simularPlano} disabled={simulando || executando}>{simulando ? 'Conferindo…' : simulacao ? 'Simular de novo' : 'Simular'}</button>
              <button class="secundario" onclick={async () => { await api.planoLimpar(); plano = []; simulacao = null; confirmando = false }} disabled={executando}>Esvaziar o plano</button>
              {#if permitido && aprovados.length && !confirmando}
                <button class="primario" onclick={() => (confirmando = true)} disabled={executando}>{executando ? 'Movendo…' : 'Mover para a Lixeira…'}</button>
              {/if}
            </div>
            {#if confirmando}
              <div class="confirmar" role="alertdialog" aria-labelledby="confirmar-titulo">
                <p id="confirmar-titulo"><strong>Mover {aprovados.length} {aprovados.length === 1 ? 'item' : 'itens'} ({tamanho(aprovados.reduce((t, r) => t + r.ganho, 0))}) para a Lixeira?</strong></p>
                <p class="sutil">Cada item é conferido de novo na hora; o que mudou desde a simulação fica onde está. Dá para restaurar pela Lixeira do Windows.</p>
                <div class="botoes">
                  <button class="primario" onclick={executarPlano}>Mover para a Lixeira</button>
                  <button class="secundario" onclick={() => (confirmando = false)}>Cancelar</button>
                </div>
              </div>
            {/if}
          </section>
        {/if}
        {#if execucao}
          {@const feitos = execucao.filter((x) => x.feito)}
          <section class="cartao">
            <h2>Resultado</h2>
            <p class="soma num">{feitos.length} {feitos.length === 1 ? 'item foi' : 'itens foram'} para a Lixeira ({tamanho(feitos.reduce((t, x) => t + x.bytes, 0))}){execucao.length > feitos.length ? ` · ${execucao.length - feitos.length} ${execucao.length - feitos.length === 1 ? 'pulado' : 'pulados'}` : ''}. A análise na tela ainda mostra o disco de antes: analise de novo para atualizar os números.</p>
            <ul class="validadores resultado">
              {#each execucao as x (x.no)}
                <li class:falhou={!x.feito}><span aria-hidden="true">{x.feito ? '✓' : '✕'}</span> {x.feito ? 'Na Lixeira' : `Pulado: ${x.motivo}`} · <span class="l-tecnico">{x.pasta}</span></li>
              {/each}
            </ul>
          </section>
        {/if}
        <section class="cartao">
          <h2>Executar de verdade</h2>
          <label class="opcao"><input type="checkbox" checked={permitido} onchange={(e) => permitirExecutar(e.currentTarget.checked)} /> Permitir mover itens do plano para a Lixeira</label>
          <p class="sutil">Desligado por padrão. Ligado, o botão "Mover para a Lixeira" aparece depois de uma simulação e pede confirmação. Mover para a Lixeira nunca apaga de vez: se a Lixeira de uma unidade não comporta um item, ele é recusado. Só esvaziar a Lixeira e a limpeza oficial do Windows, logo abaixo, são definitivos, e cada um pede a própria confirmação.</p>
          {#if permitido}
            <h3 class="sub-titulo">Esvaziar a Lixeira</h3>
            <p class="sutil">Apaga de vez o que já está na Lixeira de uma unidade. Não tem volta.</p>
            <ul class="validadores historico">
              {#each listaLixeiras as l (l.letra)}
                <li class="linha-lixeira">
                  <span>{l.letra}: · {l.itens ? `${tamanho(l.bytes)} em ${numero(l.itens)} ${l.itens === 1 ? 'item' : 'itens'}` : 'vazia'}</span>
                  {#if l.itens && confirmarLixeira !== l.letra}
                    <button class="link" onclick={() => (confirmarLixeira = l.letra)} disabled={esvaziando !== null}>{esvaziando === l.letra ? 'Esvaziando…' : 'Esvaziar…'}</button>
                  {/if}
                </li>
                {#if confirmarLixeira === l.letra}
                  <li><div class="confirmar" role="alertdialog" aria-label={`Confirmar esvaziar a Lixeira de ${l.letra}:`}>
                    <p><strong>Esvaziar a Lixeira de {l.letra}: ({tamanho(l.bytes)})? Os itens não poderão ser restaurados.</strong></p>
                    <div class="botoes">
                      <button class="primario" onclick={() => esvaziarLixeira(l.letra)}>Esvaziar de vez</button>
                      <button class="secundario" onclick={() => (confirmarLixeira = null)}>Cancelar</button>
                    </div>
                  </div></li>
                {/if}
              {/each}
            </ul>
            {#if avisoLixeira}<p class="sutil" aria-live="polite">{avisoLixeira}</p>{/if}

            <h3 class="sub-titulo">Repositório de componentes do Windows (WinSxS)</h3>
            <p class="sutil">A limpeza oficial do Windows (DISM, sem remover a possibilidade de desinstalar atualizações) apaga versões antigas de componentes que não são mais usadas. Leva vários minutos e não tem volta.</p>
            {#if comp?.fase === 'limpando'}
              <p class="soma">Limpando… isso pode levar vários minutos; o programa continua funcionando.</p>
            {:else}
              {#if comp?.fase === 'pronto'}
                <p class="soma num">Concluído: {comp.liberado !== null ? `${tamanho(comp.liberado)} livres a mais na unidade do Windows` : 'espaço liberado não medido'}.{comp.reiniciar ? ' O Windows pede reiniciar para terminar.' : ''}</p>
              {:else if comp?.fase === 'falhou'}
                <p class="soma">Não concluiu: {comp.erro}</p>
              {/if}
              <button class="secundario" onclick={limparComponentes}>Limpar com o DISM</button>
              {#if comp && !comp.elevado}<p class="sutil">O Windows vai pedir a permissão de administrador. Funciona com o programa instalado pelo instalador (numa pasta que só administradores alteram); senão, abra o programa como administrador.</p>{/if}
            {/if}
          {/if}
          {#if historicoOps.length}
            <h3 class="sub-titulo">Histórico</h3>
            <ul class="validadores historico">
              {#each historicoOps as h (h.quando)}
                <li>{new Date(h.quando * 1000).toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' })} · {h.feitos} {h.feitos === 1 ? 'item' : 'itens'} para a Lixeira ({tamanho(h.bytes)}){h.pulados ? ` · ${h.pulados} ${h.pulados === 1 ? 'pulado' : 'pulados'}` : ''}</li>
              {/each}
            </ul>
          {/if}
        </section>
      </div>
    {:else if pronto && tela === 'diagnostico'}
      <div class="painel">
        <section class="cartao">
          <h2>Diagnóstico</h2>
          <p class="soma">Só o que tem uma referência para comparar: o tamanho que o launcher declara, a faixa típica das regras, o ritmo de crescimento da unidade ou a data dos arquivos. Nada é alterado.</p>
        </section>
        <section class="cartao">
          <h2>Alertas</h2>
          {#if listaAlertas === null}
            <p class="soma">Procurando…</p>
          {:else if listaAlertas.length === 0}
            <p class="soma">Nenhum alerta nesta análise: nada ficou fora das referências.</p>
          {:else}
            <ul class="dicas">
              {#each listaAlertas as a, i (i)}
                {@const t = textoAlerta(a)}
                <li>
                  <div><strong>{t.titulo}</strong><p>{t.texto}</p><span class="l-tecnico" title={a.pasta}>{a.pasta}</span></div>
                  {#if a.tipo === 'crescimento-rapido'}
                    <button class="link" onclick={() => (tela = 'painel')}>Ver no Painel</button>
                  {:else if a.no !== null && a.pai !== null}
                    <button class="link" onclick={() => abrir(a.pai!, true, a.no!)}>Ver no Explorador</button>
                  {/if}
                </li>
              {/each}
            </ul>
          {/if}
        </section>
        <section class="cartao">
          <h2>Arquivos duplicados</h2>
          {#if !dup || dup.fase === 'parado' || dup.fase === 'cancelado'}
            <p class="soma">Compara arquivos de 1 MB ou mais com o mesmo tamanho: primeiro o começo e o fim, depois o arquivo inteiro, só dos que empatarem. Arquivos na nuvem nunca são baixados, e arquivos de jogos, programas e do Windows ficam de fora (cópias iguais ali são normais). A leitura roda com prioridade baixa e pode ser cancelada.{dup?.fase === 'cancelado' ? ' A última busca foi cancelada.' : ''}</p>
            <button class="primario" onclick={procurarDuplicados}>Procurar duplicados</button>
          {:else if dup.fase === 'procurando'}
            {@const parte = dup.etapa === 2 && dup.bytes_total > 0 ? dup.bytes_lidos / dup.bytes_total : dup.total > 0 ? dup.feitos / dup.total : 0}
            <p class="soma num">{dup.etapa === 2 ? `Lendo os arquivos inteiros que empataram: ${numero(dup.feitos)} de ${numero(dup.total)}` : `Comparando começo e fim: ${numero(dup.feitos)} de ${numero(dup.total)} arquivos`} · {tamanho(dup.bytes_lidos)} lidos</p>
            <div class="barra" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(parte * 100)} aria-label="Busca de duplicados"><span style={`width:${Math.round(parte * 100)}%`}></span></div>
            <button class="secundario" onclick={() => api.duplicadosCancelar()}>Cancelar</button>
          {:else if dup.fase === 'pronto'}
            <p class="soma num">{dup.quantos_grupos ? `${numero(dup.quantos_grupos)} grupos de arquivos iguais · ${tamanho(dup.recuperavel)} em cópias (mantendo uma de cada)` : 'Nenhum arquivo duplicado entre os que foram comparados.'}{dup.ilegiveis ? ` · ${numero(dup.ilegiveis)} arquivos não puderam ser lidos (em uso ou sem permissão)` : ''}</p>
            {#if dup.grupos.length}
              <ul class="dups">
                {#each dup.grupos.slice(0, 50) as g, i (i)}
                  <li>
                    <div class="dup-topo"><span class="ponto" style={amostra(g.categoria)} aria-hidden="true"></span><strong class="num">{tamanho(g.tamanho)} × {g.arquivos.length}</strong><span class="bloco-dica">{CATEGORIA[g.categoria]} · {tamanho(g.recuperavel)} em cópias</span></div>
                    <ul>
                      {#each g.arquivos as f (f.no)}
                        <li><span class="l-tecnico" title={f.pasta}>{f.pasta}</span>
                          <span class="dup-acoes"><button class="link" onclick={() => alternarPlano(f.no, f.pasta)} aria-pressed={plano.includes(f.no)}>{plano.includes(f.no) ? 'No plano' : 'Ao plano'}</button>{#if f.pai !== null}<button class="link" onclick={() => abrir(f.pai!, true, f.no)} aria-label={`Ver ${f.pasta} no Explorador`}>Ver</button>{/if}</span></li>
                      {/each}
                    </ul>
                  </li>
                {/each}
              </ul>
            {/if}
            <button class="secundario" onclick={procurarDuplicados}>Procurar de novo</button>
          {/if}
        </section>
        <section class="cartao">
          <h2>Relatório</h2>
          <p class="soma">Uma página (HTML) ou uma planilha (CSV) com o espaço por categoria, os alertas, o que mudou e, se você já procurou, os duplicados. O arquivo vai para a pasta Downloads; nada é enviado para fora do computador.</p>
          <label class="opcao"><input type="checkbox" bind:checked={caminhosCompletos} /> Incluir caminhos completos (por padrão, a pasta do seu perfil aparece como %USERPROFILE%, sem o seu nome de usuário)</label>
          <div class="botoes">
            <button class="primario" onclick={() => gerarRelatorio('html')}>Baixar relatório (HTML)</button>
            <button class="secundario" onclick={() => gerarRelatorio('csv')}>Baixar planilha (CSV)</button>
          </div>
          <p class="sutil" aria-live="polite">{relatorioAviso}</p>
        </section>
      </div>
    {:else if pronto && tela === 'aplicativos'}
      <div class="painel">
        <section class="cartao">
          <h2>Aplicativos</h2>
          {#if listaApps === null}
            <p class="soma">Juntando os programas reconhecidos…</p>
          {:else if listaApps.length === 0}
            <p class="soma">Nenhum programa reconhecido nesta análise.</p>
          {:else}
            <p class="soma num">{listaApps.length} programas e componentes · {tamanho(listaApps.reduce((t, a) => t + a.tamanho, 0))} nesta unidade · reconhecidos pelo Registro do Windows, pelos pacotes da Microsoft Store e pelas regras</p>
          {/if}
        </section>
        {#if listaApps?.length}
          <section class="cartao">
            <ul class="apps">
              {#each listaApps as a, i (`${i}:${a.nome}`)}
                <li>
                  <span class="ponto" style={amostra(a.categoria)} aria-hidden="true"></span>
                  <span class="l-nome"><span class="l-titulo">{a.nome}</span>
                    <span class="l-tecnico" title={a.pastas.map((p) => p.pasta).join('\n')}>{CATEGORIA[a.categoria]} · {SEGURANCA[a.seguranca]} · {a.pastas.length === 1 ? a.pastas[0].pasta : `${a.pastas.length} pastas`}</span></span>
                  <strong class="num">{tamanho(a.tamanho)}</strong>
                  {#if a.pastas[0].pai !== null}<button class="link" onclick={() => abrir(a.pastas[0].pai!, true, a.pastas[0].no)} aria-label={`Abrir ${a.nome} no Explorador`}>Abrir</button>{:else}<span></span>{/if}
                </li>
              {/each}
            </ul>
          </section>
        {/if}
      </div>
    {:else if pronto && unidade && tela === 'painel'}
      <div class="painel">
        <section class="heroi">
          <div>
            <p class="heroi-sub">{unidade.rotulo || 'Disco local'} ({unidade.letra}:) · {unidade.midia} · {unidade.sistema}</p>
            <h1 class="heroi-num num">{tamanho(usadoDisco)} <span>usados</span></h1>
            <p class="heroi-sub num">{tamanho(unidade.livre)} livres de {tamanho(unidade.total)} · {numero(progresso?.entradas ?? 0)} itens{progresso?.salva_em ? '' : ` analisados em ${progresso?.segundos.toFixed(1)} s`}{progresso?.metodo.startsWith('mft') ? ' · leitura rápida (MFT)' : ''}</p>
            {#if progresso?.salva_em}
              <p class="heroi-salva">Análise salva {haQuanto(progresso.salva_em)}: pode estar desatualizada.
                <button class="link" onclick={() => unidade && analisar(unidade)}>Analisar de novo</button></p>
            {/if}
            <button class="primario" onclick={() => abrir(0)}>Explorar a unidade</button>
          </div>
          <svg class="anel" viewBox="0 0 120 120" role="img" aria-label={`${pctTxt(usadoDisco, unidade.total)} usado`}>
            <circle cx="60" cy="60" r="50" class="anel-fundo" />
            <circle cx="60" cy="60" r="50" class="anel-uso" pathLength="100"
              stroke-dasharray={`${pct(usadoDisco, unidade.total)} 100`} />
            <text x="60" y="58" class="anel-txt">{pctTxt(usadoDisco, unidade.total)}</text>
            <text x="60" y="76" class="anel-sub">ocupado</text>
          </svg>
        </section>

        {#if resumo}
          {@const cats = ORDEM_CATEGORIAS.map((c) => [c, resumo!.categorias.find(([k]) => k === c)?.[1] ?? 0] as [Categoria, number]).filter(([, v]) => v > 0)}
          <section class="cartao">
            <h2>Para onde foi o espaço</h2>
            <div class="pilha" role="img" aria-label={cats.map(([c, v]) => `${CATEGORIA[c]}: ${tamanho(v)}`).join('; ')}>
              {#each cats as [c, v] (c)}
                <div style={`width:${pct(v, resumo.total)}%;${amostra(c)}`} title={`${CATEGORIA[c]}: ${tamanho(v)}`}></div>
              {/each}
            </div>
            <ul class="legenda">
              {#each cats as [c, v] (c)}
                <li><button class="link-legenda" onclick={() => verCategoria(c)} title={`Ver as pastas de ${CATEGORIA[c].toLowerCase()} no Explorador`}>
                  <span class="ponto" style={amostra(c)}></span>{CATEGORIA[c]}<span class="num">{tamanho(v)}</span><span class="pct num">{pctTxt(v, resumo.total)}</span></button></li>
              {/each}
            </ul>
          </section>
          {#if dicas.length}
            <section class="cartao">
              <h2>O que chama atenção</h2>
              <ul class="dicas">
                {#each dicas as d, i (i)}
                  <li>
                    <div><strong>{d.titulo}</strong><p>{d.texto}</p></div>
                    {#if d.bloco && d.bloco.pai !== null}
                      <button class="link" onclick={() => abrir(d.bloco!.pai!, true, d.bloco!.no)}>Ver no Explorador</button>
                    {:else if d.categoria}
                      <button class="link" onclick={() => verCategoria(d.categoria!)}>Ver no Explorador</button>
                    {:else if d.no !== undefined}
                      <button class="link" onclick={() => abrir(0, true, d.no!)}>Ver no Explorador</button>
                    {/if}
                  </li>
                {/each}
              </ul>
            </section>
          {/if}
        {:else}
          <section class="cartao">
            <h2>Para onde foi o espaço</h2>
            <div class="pilha" aria-hidden="true">
              {#each fatia.top as it, i (it.id)}
                <div style={`width:${pct(it.alocado, usadoDisco)}%;background:${CORES[i]}`} title={amigavel(it.nome, true).nome}></div>
              {/each}
              <div style={`width:${pct(fatia.resto, usadoDisco)}%;background:${COR_OUTROS}`}></div>
            </div>
            <ul class="legenda">
              {#each fatia.top as it, i (it.id)}
                <li><span class="ponto" style={`background:${CORES[i]}`}></span>{amigavel(it.nome, true).nome}<span class="num">{pctTxt(it.alocado, usadoDisco)}</span></li>
              {/each}
            </ul>
          </section>
        {/if}

        {#if mudancas}
          {@const total = mudancas.depois - mudancas.antes}
          <section class="cartao">
            <h2>O que mudou desde a última análise ({haQuanto(mudancas.desde)})</h2>
            <p class="soma num">{total >= 0 ? 'Cresceu' : 'Diminuiu'} {tamanho(Math.abs(total))} no total ({tamanho(mudancas.antes)} → {tamanho(mudancas.depois)}){mudancas.itens.length ? '. Maiores mudanças, a partir de 50 MB:' : '. Nenhuma pasta mudou 50 MB ou mais.'}</p>
            {#if mudancas.itens.length}
              <ul class="mudancas">
                {#each mudancas.itens.slice(0, 10) as m, i (i)}
                  {@const d = m.depois - m.antes}
                  <li>
                    <span class={`mud-tipo ${d >= 0 ? 'mais' : 'menos'}`}>{d >= 0 ? '▲' : '▼'} {m.tipo}</span>
                    <span class="l-tecnico" title={m.pasta}>{m.pasta}</span>
                    <strong class="num">{d >= 0 ? '+' : '−'}{tamanho(Math.abs(d))}</strong>
                    {#if m.no !== null && m.pai !== null}
                      <button class="link" onclick={() => abrir(m.pai!, true, m.no!)} aria-label={`Ver ${m.pasta} no Explorador`}>Ver</button>
                    {:else}<span></span>{/if}
                  </li>
                {/each}
              </ul>
            {/if}
          </section>
        {/if}

        <section class="cartao">
          <h2>Uso ao longo do tempo</h2>
          <UsoNoTempo pontos={historico} />
        </section>

        <section class="grade">
          {#each raizItens.slice(0, 9) as it, i (it.id)}
            {@const a = amigavel(it.nome, true)}
            <button class="bloco" onclick={() => (it.tem_filhos ? abrir(it.id) : abrir(0))}>
              <span class="bloco-icone" style={`color:${CORES[i % CORES.length]}`}>{@render icone(it.pasta ? 'pasta' : 'arquivo')}</span>
              <span class="bloco-nome">{a.nome}</span>
              {#if a.dica}<span class="bloco-dica">{a.dica}</span>{/if}
              <span class="bloco-tam num">{tamanho(it.alocado)}</span>
              <span class="barra fina" aria-hidden="true"><span style={`width:${pct(it.alocado, usadoDisco)}%;background:${CORES[i % CORES.length]}`}></span></span>
              <span class="bloco-pct num">{pctTxt(it.alocado, usadoDisco)} do disco{#if it.atributos & ATRIB.ACESSO_NEGADO} · sem acesso{/if}</span>
            </button>
          {/each}
        </section>

        {#if maioresArquivos.length}
          <section class="cartao">
            <h2>Maiores arquivos</h2>
            <ul class="arquivos">
              {#each maioresArquivos as f (f.id)}
                <li>
                  <button onclick={() => abrir(f.pai, true, f.id)}>
                    <span class="l-icone">{@render icone('arquivo')}</span>
                    <span class="l-nome">
                      <span class="l-titulo">{amigavel(f.nome, f.pai === 0).nome}</span>
                      <span class="l-tecnico">{f.pasta_de}</span>
                    </span>
                    <strong class="num">{tamanho(f.alocado)}</strong>
                  </button>
                </li>
              {/each}
            </ul>
          </section>
        {/if}
      </div>
    {:else if pronto && tela === 'explorador'}
      <nav class="migalhas" aria-label="Caminho">
        {#each trilha as [id, nome], i (id)}
          {#if i > 0}<span class="sep" aria-hidden="true">›</span>{/if}
          <button onclick={() => abrir(id)} aria-current={id === no ? 'page' : undefined}>{i === 1 ? amigavel(nome, true).nome : nome}</button>
        {/each}
        <span class="info num">{tamanho(alocadoPasta)}</span>
      </nav>
      <div class="explorador">
        <section class="lista">
          <div class="filtros">
            <div class="campo">
              <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
              <input bind:this={campoBusca} type="search" bind:value={busca} oninput={aoBuscar} onkeydown={teclasBusca}
                placeholder={`Buscar em ${nomePasta}  (Ctrl+F)`} aria-label={`Buscar em ${nomePasta}`} maxlength="255" spellcheck="false" />
            </div>
            <div class="chips" role="group" aria-label="Tipo de item">
              {#each [['tudo', 'Tudo'], ['pastas', 'Pastas'], ['arquivos', 'Arquivos']] as [v, t] (v)}
                <button class:ligado={tipo === v} aria-pressed={tipo === v} onclick={() => { tipo = v as Tipo; buscar() }}>{t}</button>
              {/each}
            </div>
            <select bind:value={minimo} onchange={buscar} aria-label="Tamanho mínimo">
              {#each MINIMOS as m (m.v)}<option value={m.v}>{m.t}</option>{/each}
            </select>
            <select bind:value={categoriaBusca} onchange={buscar} aria-label="Categoria">
              <option value="">Todas as categorias</option>
              {#each ORDEM_CATEGORIAS as c (c)}<option value={c}>{CATEGORIA[c]}</option>{/each}
            </select>
          </div>
          <div class="cabecalho">
            {#if emBusca}
              <span aria-live="off">{encontrados === 0 ? 'Nada encontrado' : encontrados > total
                ? `${numero(encontrados)} encontrados · os ${numero(total)} maiores`
                : `${numero(encontrados)} encontrados`}</span>
              <button class="limpar" onclick={limparBusca}>Limpar busca</button>
            {:else}
              <span title="← → abrem e fecham pastas · Enter ou duplo clique entra · Backspace volta">{numero(total)} {total === 1 ? 'linha' : 'linhas'} · ← → abrem pastas</span>
              <select bind:value={ordem} onchange={() => abrir(no)} aria-label="Ordenar por">
                <option value="alocado">Maior no disco</option>
                <option value="logico">Maior tamanho</option>
                <option value="arquivos">Mais arquivos</option>
                <option value="nome">Nome</option>
              </select>
            {/if}
          </div>
          <!-- O papel é "tree" ou "listbox" (os dois interativos); o Svelte não avalia papel dinâmico. -->
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <div class="rolagem" bind:this={lista} bind:clientHeight={alturaLista} onscroll={aoRolar} onkeydown={teclas}
            role={emBusca ? 'listbox' : 'tree'} tabindex="0" aria-label={emBusca ? `Resultados da busca em ${nomePasta}` : `Conteúdo de ${nomePasta}`}
            aria-activedescendant={total > 0 ? `op-${ativo}` : undefined}>
            <div class="espaco" style={`height:${total * LINHA}px`}>
              {#each visiveis as i (i)}
                {@const it = pegar(i, versao)}
                {#if it}
                  {@const a = rotulo(it)}
                  {@const arv = 'nivel' in it ? it : null}
                  <!-- O teclado é tratado na lista (aria-activedescendant); clique e duplo clique são atalhos do mouse. -->
                  <!-- svelte-ignore a11y_click_events_have_key_events -->
                  <div id={`op-${i}`} role={arv ? 'treeitem' : 'option'} tabindex="-1" aria-selected={i === ativo}
                    aria-level={arv ? arv.nivel + 1 : undefined}
                    aria-setsize={arv ? arv.irmaos : total} aria-posinset={arv ? arv.posicao : i + 1}
                    aria-expanded={arv && arv.tem_filhos ? arv.aberta : undefined}
                    aria-label={descrever(it)} class="linha" class:ativa={i === ativo} class:ignorada={it.ignorado} style={`top:${i * LINHA}px`}
                    onclick={() => { ativo = i; lista?.focus(); if (!arv) entrar(i) }} ondblclick={() => arv && entrar(i)}
                    title={it.nota || a.dica || it.nome}>
                    {#if arv}
                      <span class="guia" style={`width:${arv.nivel * 18 + 22}px`}>
                        {#if arv.tem_filhos}
                          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
                          <span class="seta" class:aberta={arv.aberta} aria-hidden="true"
                            onclick={(e) => { e.stopPropagation(); ativo = i; lista?.focus(); alternar(i, !arv.aberta) }}>›</span>
                        {/if}
                      </span>
                    {/if}
                    <span class="l-icone" style={`color:${corDe(it)}`}>{@render icone(it.pasta ? 'pasta' : 'arquivo')}</span>
                    <span class="l-nome">
                      <span class="l-titulo">{a.nome}</span>
                      {#if 'pasta_de' in it}<span class="l-tecnico">{it.pasta_de}</span>
                      {:else if a.nome !== it.nome}<span class="l-tecnico">{it.nome}</span>
                      {:else if it.classe_propria && it.categoria !== 'sistema'}<span class="l-dono">{CATEGORIA[it.categoria]}{it.dono && it.dono !== it.nome ? ` · ${it.dono}` : ''}</span>{/if}
                    </span>
                    {#if it.ignorado}<span class="etiqueta">ignorado</span>
                    {:else if it.nota}<span class="etiqueta nota" title={it.nota}>nota</span>
                    {:else if it.atributos & ATRIB.ACESSO_NEGADO}<span class="etiqueta atencao">sem acesso</span>
                    {:else if it.atributos & ATRIB.NUVEM}<span class="etiqueta">na nuvem</span>
                    {:else if it.atributos & ATRIB.REPARSE}<span class="etiqueta">atalho</span>
                    {:else if it.seguranca === 'protegido'}<span class="etiqueta protegido">protegido</span>
                    {:else if it.seguranca === 'nao-modificar'}<span class="etiqueta">não modificar</span>{:else}<span></span>{/if}
                    <span class="l-num num"><strong>{tamanho(it.alocado)}</strong><small>{pctTxt(it.alocado, base(it))}</small></span>
                  </div>
                {:else}
                  <div id={`op-${i}`} role={emBusca ? 'option' : 'treeitem'} tabindex="-1" aria-selected={i === ativo}
                    aria-label="Carregando" class="linha vazia" style={`top:${i * LINHA}px`}><span class="l-icone"></span><span class="barra-carga"></span></div>
                {/if}
              {/each}
            </div>
            {#if total === 0}<p class="nada">{emBusca ? 'Nenhum item atende à busca.' : 'Pasta vazia.'}</p>{/if}
          </div>
          {#if selecionado}
            {@const s = selecionado}
            <div class="detalhes">
              {#if editandoNota}
                <input class="nota-campo" bind:this={campoNota} bind:value={textoNota} onkeydown={teclasNota} onblur={salvarNota}
                  maxlength="500" placeholder="Escreva uma nota pessoal (Enter guarda, Esc cancela)" aria-label={`Nota sobre ${rotulo(s).nome}`} />
              {:else}
                <div class="d-nome"><strong>{rotulo(s).nome}</strong>
                  {#if s.nota}<span class="d-nota">“{s.nota}”</span>{:else if rotulo(s).dica}<span>{rotulo(s).dica}</span>{/if}</div>
                <dl class="num">
                  <div><dt>No disco</dt><dd>{tamanho(s.alocado)}</dd></div>
                  <div><dt>Tamanho</dt><dd>{tamanho(s.logico)}</dd></div>
                  {#if s.pasta}<div><dt>Arquivos</dt><dd>{numero(s.arquivos)}</dd></div>{/if}
                </dl>
                <div class="classe">
                  <span class={`chip seg-${s.seguranca}`}>{SEGURANCA[s.seguranca]}</span>
                  <span class="chip">{CATEGORIA[s.categoria]}</span>
                  {#if s.dono}<span class="chip">{s.dono}</span>{/if}
                </div>
                <div class="acoes">
                  <button onclick={() => (explicar = !explicar)} aria-expanded={explicar} title="Por que essa classificação? (tecla P)">Por quê?</button>
                  <button onclick={marcarJogo} title="Corrija a identificação de jogos; vale nas próximas análises (tecla J)">
                    {s.jogo_marcado === true || s.jogo_marcado === false ? 'Desfazer marcação' : s.categoria === 'jogo' ? 'Não é um jogo' : 'É um jogo'}</button>
                  <button onclick={alternarIgnorado} aria-pressed={s.ignorado} title="Ignorar este item nas listas de maiores e nas recomendações (tecla I)">{s.ignorado ? 'Ignorado' : 'Ignorar'}</button>
                  <button onclick={editarNota} title="Nota pessoal sobre este item (tecla N)">{s.nota ? 'Editar nota' : 'Nota'}</button>
                  <button onclick={() => alternarPlano(s.id, rotulo(s).nome)} aria-pressed={plano.includes(s.id)} title="Plano de operações em simulação: nada é alterado (tecla A)">{plano.includes(s.id) ? 'No plano' : 'Ao plano'}</button>
                </div>
              {/if}
              {#if explicar && explicacao}
                <section class="porque" aria-label="Por que essa classificação?" aria-live="polite">
                  <h3>Por que “{CATEGORIA[explicacao.categoria]} · {SEGURANCA[explicacao.seguranca]}”?</h3>
                  {#if explicacao.herdado_de}<p class="herdado">Herdado de <span class="mono">{explicacao.herdado_de[1]}</span></p>{/if}
                  <ol>
                    {#each explicacao.motivos as m, k (k)}
                      <li>
                        <strong>{m.texto}</strong>
                        <span class="meta">{CAMADA[m.camada]} · {CONFIANCA[m.confianca]}</span>
                        <span class="mono">{m.fonte}</span>
                      </li>
                    {/each}
                  </ol>
                </section>
              {/if}
            </div>
          {/if}
        </section>
        <div class="lado-mapa">
          <div class="legenda-mapa" role="group" aria-label="Cores do mapa por categoria. Escolha uma para destacá-la">
            {#each legendaMapa as l (l.c)}
              <button class:apagada={foco !== null && foco !== l.c} aria-pressed={foco === l.c} onclick={() => (foco = foco === l.c ? null : l.c)}
                title={`${CATEGORIA[l.c]}: ${tamanho(l.bytes)} neste mapa`}>
                <span class="ponto" style={amostra(l.c)}></span>{CATEGORIA[l.c]}
              </button>
            {/each}
            <button class="texturas" aria-pressed={texturas} onclick={alternarTexturas} title="Linhas que diferenciam as categorias sem depender só da cor">Texturas</button>
          </div>
          <div class="mapa" bind:this={caixa}>
          <canvas bind:this={canvas} onclick={cliqueTreemap} onmousemove={moverTreemap} onmouseleave={() => (dica = null)} aria-hidden="true"></canvas>
          {#if dica}<div class="dica" style={`left:${dica.x + 14}px;top:${dica.y + 14}px`}><strong>{dica.nome}</strong><span class="num">{dica.tam}{dica.cat ? ` · ${dica.cat}` : ''}</span></div>{/if}
          </div>
        </div>
      </div>
    {:else}
      <div class="inicio">
        <section class="inicio-topo">
          <img class="logo grande" src={logo} alt="" />
          <div>
            <h1>Descubra o que ocupa o seu disco</h1>
            <p>A análise só lê o disco: nada é alterado, e os resultados ficam neste computador.</p>
          </div>
        </section>
        {#if unidades.length}
          <section class="cartao">
            <h2>Seu armazenamento</h2>
            <p class="soma num">{tamanho(somaUsado)} usados de {tamanho(somaTotal)} · {tamanho(somaTotal - somaUsado)} livres em {unidades.length} {unidades.length === 1 ? 'unidade' : 'unidades'}</p>
            <div class="pilha" role="img" aria-label={unidades.map((u) => `${u.letra}: ${tamanho(u.total - u.livre)} usados de ${tamanho(u.total)}`).join('; ')}>
              {#each unidades as u, i (u.letra)}
                <div style={`width:${pct(u.total - u.livre, somaTotal)}%;background:${CORES[i % CORES.length]}`} title={`${u.letra}: ${tamanho(u.total - u.livre)} usados`}></div>
              {/each}
              <div style={`width:${pct(somaTotal - somaUsado, somaTotal)}%;background:${COR_OUTROS}`} title="Livre"></div>
            </div>
            <ul class="legenda">
              {#each unidades as u, i (u.letra)}
                <li><span class="ponto" style={`background:${CORES[i % CORES.length]}`}></span>{u.letra}: {u.rotulo || 'Disco local'}<span class="num">{tamanho(u.total - u.livre)}</span></li>
              {/each}
              <li><span class="ponto" style={`background:${COR_OUTROS}`}></span>Livre<span class="num">{tamanho(somaTotal - somaUsado)}</span></li>
            </ul>
          </section>
          <section class="grade">
            {#each unidades as u, i (u.letra)}
              <button class="bloco" onclick={() => analisar(u)} disabled={analisando}>
                <span class="bloco-icone" style={`color:${CORES[i % CORES.length]}`}>{@render icone('disco')}</span>
                <span class="bloco-nome">{u.letra}: {u.rotulo || 'Disco local'}</span>
                <span class="bloco-dica">{u.midia} · {u.sistema}{u.removivel ? ' · removível' : ''}</span>
                <span class="bloco-tam num">{tamanho(u.livre)} <small>livres</small></span>
                <span class="barra fina" aria-hidden="true"><span style={`width:${pct(u.total - u.livre, u.total)}%;background:${CORES[i % CORES.length]}`}></span></span>
                <span class="bloco-pct num">{pctTxt(u.total - u.livre, u.total)} ocupado de {tamanho(u.total)} · Analisar</span>
              </button>
            {/each}
          </section>
        {/if}
        {#if regras}
          <section class="cartao regras" aria-labelledby="regras-titulo">
            <div class="regras-topo">
              <div>
                <h2 id="regras-titulo">Regras de identificação</h2>
                <p class="num">Versão {regras.ativa.versao} · {regras.origem === 'embutido' ? 'embutida no programa' : 'baixada e conferida'} · {regras.ativa.regras} regras · {dataBr(regras.ativa.data)}</p>
                <p class="sutil">{situacaoRegras(regras)}</p>
              </div>
              <button class="secundario" onclick={procurarRegras} disabled={regras.procurando}>Procurar agora</button>
            </div>
            <details>
              <summary>Ajustes das regras</summary>
              <label class="opcao">
                <input type="checkbox" checked={regras.atualizar} onchange={(e) => ajustarRegras(e.currentTarget.checked, regras?.fixar ?? null)} />
                Procurar versão nova uma vez por dia
              </label>
              <p class="sutil">A busca só baixa dois arquivos públicos das Releases do GitHub e não envia nada sobre você nem sobre seus arquivos. Cada pacote é conferido pela assinatura antes de valer, e nenhum pacote consegue liberar o que o programa protege.</p>
              <fieldset>
                <legend>Versão em uso</legend>
                <label class="opcao"><input type="radio" name="regras-versao" checked={regras.fixar === null} onchange={() => ajustarRegras(regras?.atualizar ?? true, null)} /> A mais nova (recomendado)</label>
                {#each regras.guardadas as g (g.versao)}
                  <label class="opcao" class:invalida={!g.pacote}>
                    <input type="radio" name="regras-versao" disabled={!g.pacote} checked={regras.fixar === g.versao} onchange={() => ajustarRegras(regras?.atualizar ?? true, g.versao)} />
                    Versão {g.versao}{g.pacote ? ` · ${g.pacote.regras} regras · ${dataBr(g.pacote.data)}` : ` · não vale: ${g.problema}`}
                  </label>
                {/each}
                <label class="opcao"><input type="radio" name="regras-versao" checked={regras.fixar === regras.embutida.versao} onchange={() => ajustarRegras(regras?.atualizar ?? true, regras?.embutida.versao ?? null)} /> Versão {regras.embutida.versao}, embutida no programa · {regras.embutida.regras} regras</label>
              </fieldset>
            </details>
            <p class="sutil" aria-live="polite">{regrasAviso}</p>
          </section>
        {/if}
        {#if infoSobre}
          <section class="cartao regras" aria-labelledby="sobre-titulo">
            <h2 id="sobre-titulo">Sobre</h2>
            <p class="num">Intelligent Disk Analyzer {infoSobre.versao} · gratuito, código aberto (MIT ou Apache-2.0; componentes de terceiros em LICENCAS-TERCEIROS.txt, na pasta do programa) · sem telemetria{infoSobre.administrador ? ' · aberto como administrador' : ''}</p>
            <p class="sutil">Programa em <span class="l-tecnico">{infoSobre.pasta_programa}</span>; seus dados (análises, histórico, regras baixadas, ajustes) em <span class="l-tecnico">{infoSobre.pasta_dados}</span>. Fora dessas pastas, o programa só grava o que o Windows exige da instalação (atalho no Menu Iniciar e a entrada em "Aplicativos instalados") e, quando você pede, a cópia de um jogo para outra unidade e o relatório na pasta Downloads.</p>
            {#if atual}
              {#if atual.versao}
                <p><strong>Versão {atual.versao} disponível</strong> · {tamanho(atual.tamanho)}</p>
                {#if atual.notas}<p class="sutil notas">{atual.notas}</p>{/if}
                {#if atual.instalado}
                  <button class="primario" disabled={!!atualizando} onclick={() => atualizar('instalando')}>{atualizando === 'instalando' ? 'Baixando e conferindo…' : 'Baixar e instalar'}</button>
                  <p class="sutil">O programa confere a assinatura e fecha; o Windows pede a permissão de administrador. Seus dados ficam.</p>
                {:else}
                  <p class="sutil">Esta cópia não veio do instalador. Instale a versão nova por ele.</p>
                {/if}
              {:else}
                <p class="sutil">{atualizando === 'procurando' ? 'Procurando versão nova…' : atual.ultima ? (atual.erro ? `Última busca ${haQuanto(atual.ultima)}: não foi possível (${atual.erro}).` : `Última busca ${haQuanto(atual.ultima)}: em dia.`) : 'Ainda não procurou versão nova.'}</p>
              {/if}
              {#if !atual.versao}<button class="secundario" disabled={!!atualizando} onclick={() => atualizar('procurando')}>Procurar versão nova</button>{/if}
              <label class="opcao"><input type="checkbox" checked={atual.procurar} onchange={(e) => api.atualizacaoAjustar(e.currentTarget.checked).then((a) => (atual = a)).catch((x) => (atualErro = String(x)))} /> Procurar versão nova do programa uma vez por dia (só avisa; não instala sozinho)</label>
              <p class="sutil" aria-live="polite">{atualErro}</p>
            {/if}
          </section>
        {/if}
      </div>
    {/if}
    <div class="sr" aria-live="polite">{anuncio}</div>
  </main>
</div>

<style>
  .app { display: grid; grid-template-columns: 288px 1fr; height: 100vh; }
  .trilho { background: var(--ida-rail); border-right: 1px solid var(--ida-line); padding: var(--ida-space-5) var(--ida-space-4);
    display: flex; flex-direction: column; gap: var(--ida-space-3); overflow: auto; }
  .marca { display: flex; align-items: center; gap: var(--ida-space-3); font-weight: 800; font-size: var(--ida-text-md); line-height: 1.15; margin-bottom: var(--ida-space-3); }
  .logo { width: 36px; height: 36px; object-fit: contain; flex: none; }
  .notas { white-space: pre-line; }
  .logo.grande { width: 80px; height: 80px; margin: 0 auto var(--ida-space-2); }
  .menu { display: grid; gap: var(--ida-space-1); margin-bottom: var(--ida-space-2); }
  .menu button { display: flex; align-items: center; gap: var(--ida-space-3); background: none; border: 0; border-radius: var(--ida-radius-sm);
    padding: 10px var(--ida-space-3); color: var(--ida-text-muted); cursor: pointer; font-weight: 600; }
  .menu button:hover { background: var(--ida-surface); color: var(--ida-text); }
  .menu button.ativo { background: var(--ida-nav-active-bg); color: var(--ida-nav-active); }
  .rotulo-secao { font-size: var(--ida-text-xs); text-transform: uppercase; letter-spacing: .08em; color: var(--ida-text-muted); margin: var(--ida-space-2) var(--ida-space-1) 0; }
  .unidade { text-align: left; background: var(--ida-surface); border: 1px solid var(--ida-line); border-radius: var(--ida-radius-md);
    padding: var(--ida-space-4); cursor: pointer; display: grid; gap: var(--ida-space-2); transition: border-color .15s, background .15s; }
  .unidade:hover:not(:disabled) { background: var(--ida-surface-raised); }
  .unidade.atual { border-color: var(--ida-nav-active); }
  .unidade:disabled { opacity: .55; cursor: default; }
  .u-topo { display: flex; gap: var(--ida-space-2); align-items: baseline; }
  .u-letra { font-weight: 800; font-size: var(--ida-text-lg); }
  .u-rotulo { color: var(--ida-text-muted); flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .selo { font-size: var(--ida-text-xs); border: 1px solid var(--ida-line); border-radius: 999px; padding: 0 var(--ida-space-2); color: var(--ida-text-muted); }
  .rapida { display: flex; align-items: center; gap: var(--ida-space-2); cursor: pointer; font-weight: 600; font-size: var(--ida-text-sm); margin: 0 var(--ida-space-1); position: relative; }
  .rapida.off { cursor: default; opacity: .6; }
  .rapida input { position: absolute; opacity: 0; width: 34px; height: 20px; margin: 0; cursor: inherit; }
  .chave { width: 34px; height: 20px; border-radius: 999px; background: var(--ida-line); position: relative; flex: none; transition: background .15s; }
  .chave::after { content: ''; position: absolute; top: 3px; left: 3px; width: 14px; height: 14px; border-radius: 50%; background: var(--ida-text); transition: transform .15s; }
  .rapida input:checked + .chave { background: var(--ida-nav-active); }
  .rapida input:checked + .chave::after { transform: translateX(14px); background: #fff; }
  .rapida input:focus-visible + .chave { box-shadow: 0 0 0 2px var(--ida-bg, #0b0c10), 0 0 0 4px var(--ida-nav-active); }
  .rapida-dica { margin: 0 var(--ida-space-1) var(--ida-space-2); font-size: var(--ida-text-xs); color: var(--ida-text-muted); line-height: 1.45; }
  .u-numeros { font-size: var(--ida-text-xs); color: var(--ida-text-muted); }
  .barra { height: 8px; background: var(--ida-line); border-radius: 999px; overflow: hidden; display: block; }
  .barra > div, .barra > span { height: 100%; display: block; background: var(--ida-nav-active); border-radius: 999px; }
  .barra.fina { height: 6px; }
  main { display: flex; flex-direction: column; min-width: 0; min-height: 0; overflow: auto; }
  .aviso { margin: var(--ida-space-4); padding: var(--ida-space-3) var(--ida-space-4); border-radius: var(--ida-radius-sm);
    background: rgba(244, 63, 94, .12); border: 1px solid var(--ida-safe-avoid); }
  .centro { margin: auto; text-align: center; max-width: 540px; display: grid; gap: var(--ida-space-3); padding: var(--ida-space-5); }
  .centro p { color: var(--ida-text-muted); margin: 0; line-height: 1.5; }
  h1 { font-size: var(--ida-text-xl); margin: 0; }
  .progresso { width: min(420px, 80vw); height: 10px; margin: 6px auto 0; border-radius: 999px; background: var(--ida-line); overflow: hidden; }
  .progresso > div { height: 100%; background: var(--ida-brand-gradient); border-radius: 999px; transition: width .25s; }
  .dica-hd { font-size: var(--ida-text-sm); max-width: 460px; margin: 4px auto 0 !important; }
  .pulso { width: 72px; height: 72px; margin: 0 auto var(--ida-space-2); border-radius: 50%; background: var(--ida-brand-gradient); animation: pulso 1.4s ease-in-out infinite; }
  @keyframes pulso { 0%, 100% { transform: scale(.85); opacity: .7; } 50% { transform: scale(1); opacity: 1; } }
  .secundario, .primario { justify-self: start; border-radius: 999px; padding: 10px 22px; cursor: pointer; font-weight: 700; }
  .centro .secundario { justify-self: center; }
  .secundario { background: transparent; border: 1px solid var(--ida-line); }
  .primario { background: #fff; color: #2b0f6e; border: 0; margin-top: var(--ida-space-4); }
  .painel { padding: var(--ida-space-5); display: grid; gap: var(--ida-space-4); max-width: 1180px; width: 100%; margin: 0 auto; }
  .heroi { background: var(--ida-brand-gradient); border-radius: var(--ida-radius-hero); padding: 32px 36px; display: flex;
    justify-content: space-between; align-items: center; gap: var(--ida-space-5); box-shadow: 0 18px 50px rgba(90, 36, 208, .35); }
  .heroi-num { font-size: 44px; font-weight: 800; margin: 6px 0; }
  .heroi-num span { font-size: var(--ida-text-lg); font-weight: 600; opacity: .8; }
  .heroi-sub { margin: 0; opacity: .85; }
  .heroi-salva { margin: 10px 0 0; background: rgba(0, 0, 0, .18); border-radius: 10px; padding: 8px 12px; display: inline-block; }
  .link { background: none; border: 0; color: #fff; text-decoration: underline; cursor: pointer; font-weight: 700; padding: 0 0 0 6px; }
  .ultima { margin: -6px 4px 4px; background: none; border: 0; color: var(--ida-nav-active); cursor: pointer; font-size: var(--ida-text-xs);
    font-weight: 700; text-align: left; padding: 2px 6px; }
  .ultima:disabled { opacity: .5; cursor: default; }
  .anel { width: 170px; height: 170px; flex: none; }
  .anel circle { fill: none; stroke-width: 12; }
  .anel-fundo { stroke: rgba(255, 255, 255, .18); }
  .anel-uso { stroke: #fff; stroke-linecap: round; transform: rotate(-90deg); transform-origin: 60px 60px; }
  .anel-txt { fill: #fff; font-size: 24px; font-weight: 800; text-anchor: middle; }
  .anel-sub { fill: rgba(255, 255, 255, .8); font-size: 11px; text-anchor: middle; }
  .cartao { background: var(--ida-surface); border: 1px solid var(--ida-line); border-radius: var(--ida-radius-lg); padding: 22px 26px; }
  .cartao h2 { margin: 0 0 var(--ida-space-4); font-size: var(--ida-text-lg); }
  .pilha { display: flex; height: 22px; border-radius: 999px; overflow: hidden; gap: 3px; }
  .pilha > div { height: 100%; min-width: 3px; }
  .legenda { list-style: none; padding: 0; margin: var(--ida-space-4) 0 0; display: flex; flex-wrap: wrap; gap: var(--ida-space-3) var(--ida-space-5); color: var(--ida-text-muted); font-size: var(--ida-text-sm); }
  .legenda li { display: flex; align-items: center; gap: var(--ida-space-2); }
  .legenda .num { color: var(--ida-text); font-weight: 700; }
  .ponto { width: 10px; height: 10px; border-radius: 3px; display: inline-block; }
  .inicio { padding: var(--ida-space-5); display: grid; gap: var(--ida-space-4); max-width: 1180px; width: 100%; margin: 0 auto; }
  .inicio-topo { display: flex; align-items: center; gap: var(--ida-space-5); padding: var(--ida-space-4) 0; }
  .inicio-topo .logo.grande { margin: 0; }
  .inicio-topo p { color: var(--ida-text-muted); margin: 6px 0 0; }
  .soma { color: var(--ida-text-muted); margin: -8px 0 var(--ida-space-4); }
  .bloco:disabled { opacity: .55; cursor: default; transform: none; }
  .bloco-tam small { font-size: var(--ida-text-sm); font-weight: 600; color: var(--ida-text-muted); }
  .regras-topo { display: flex; justify-content: space-between; align-items: flex-start; gap: var(--ida-space-4); }
  .regras-topo button { flex: none; white-space: nowrap; }
  .regras-topo h2 { margin-bottom: var(--ida-space-2); }
  .regras p { margin: 4px 0; }
  .regras .sutil { color: var(--ida-text-muted); font-size: var(--ida-text-sm); }
  .regras details { margin-top: var(--ida-space-3); }
  .regras summary { cursor: pointer; font-weight: 600; color: var(--ida-text-muted); }
  .regras fieldset { border: 1px solid var(--ida-line); border-radius: var(--ida-radius-md); margin: var(--ida-space-3) 0 0; padding: var(--ida-space-3) var(--ida-space-4); display: grid; gap: var(--ida-space-2); }
  .regras legend { font-weight: 600; padding: 0 6px; }
  .opcao { display: flex; gap: var(--ida-space-2); align-items: center; cursor: pointer; }
  .opcao.invalida { color: var(--ida-text-muted); cursor: default; }
  .grade { display: grid; grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: var(--ida-space-4); }
  .bloco { text-align: left; background: var(--ida-surface); border: 1px solid var(--ida-line); border-radius: var(--ida-radius-lg);
    padding: 20px; display: grid; gap: 6px; cursor: pointer; transition: transform .12s, background .12s; }
  .bloco:hover { background: var(--ida-surface-raised); transform: translateY(-2px); }
  .bloco-icone { width: 38px; height: 38px; border-radius: 12px; background: rgba(255, 255, 255, .06); display: grid; place-items: center; margin-bottom: 6px; }
  .bloco-nome { font-weight: 700; font-size: var(--ida-text-md); }
  .bloco-dica { color: var(--ida-text-muted); font-size: var(--ida-text-xs); line-height: 1.4; }
  .bloco-tam { font-size: 26px; font-weight: 800; margin-top: 4px; }
  .bloco-pct { color: var(--ida-text-muted); font-size: var(--ida-text-xs); }
  .migalhas { display: flex; align-items: center; gap: 2px; padding: var(--ida-space-3) var(--ida-space-5); border-bottom: 1px solid var(--ida-line); flex-wrap: wrap; }
  .migalhas button { background: none; border: 0; padding: 4px 8px; cursor: pointer; border-radius: 8px; color: var(--ida-text-muted); font-weight: 600; }
  .migalhas button:hover { background: var(--ida-surface); color: var(--ida-text); }
  .migalhas button[aria-current] { color: var(--ida-text); }
  .sep { color: var(--ida-text-muted); }
  .info { margin-left: auto; color: var(--ida-text-muted); font-size: var(--ida-text-sm); }
  .explorador { flex: 1; display: grid; grid-template-columns: minmax(380px, 42%) 1fr; min-height: 0; }
  .lista { border-right: 1px solid var(--ida-line); display: flex; flex-direction: column; min-height: 0; }
  .cabecalho { display: flex; justify-content: space-between; align-items: center; padding: var(--ida-space-3) var(--ida-space-5);
    color: var(--ida-text-muted); font-size: var(--ida-text-sm); }
  select { background: var(--ida-surface); color: var(--ida-text); border: 1px solid var(--ida-line); border-radius: 8px; padding: 4px 8px; }
  .filtros { display: flex; flex-wrap: wrap; gap: var(--ida-space-2); padding: var(--ida-space-3) var(--ida-space-4) 0; align-items: center; }
  .campo { flex: 1 1 220px; display: flex; align-items: center; gap: var(--ida-space-2); background: var(--ida-surface); border: 1px solid var(--ida-line);
    border-radius: 999px; padding: 0 14px; color: var(--ida-text-muted); }
  .campo:focus-within { border-color: var(--ida-nav-active); }
  .campo input { flex: 1; background: none; border: 0; outline: none; color: var(--ida-text); padding: 9px 0; font: inherit; min-width: 0; }
  .chips { display: flex; gap: 4px; background: var(--ida-surface); border: 1px solid var(--ida-line); border-radius: 999px; padding: 3px; }
  .chips button { background: none; border: 0; border-radius: 999px; padding: 5px 12px; color: var(--ida-text-muted); cursor: pointer; font-weight: 600; font-size: var(--ida-text-sm); }
  .chips button.ligado { background: var(--ida-nav-active-bg); color: var(--ida-nav-active); }
  .limpar { background: none; border: 0; color: var(--ida-nav-active); cursor: pointer; font-weight: 600; }
  .rolagem { flex: 1; min-height: 0; overflow: auto; position: relative; margin: 0 var(--ida-space-3); border-radius: 12px; outline: none; }
  .rolagem:focus-visible { box-shadow: inset 0 0 0 2px var(--ida-nav-active); }
  .espaco { position: relative; }
  .linha { position: absolute; left: 0; right: 0; height: 52px; display: flex; gap: var(--ida-space-3); align-items: center;
    border-radius: 12px; padding: 0 var(--ida-space-3); cursor: pointer; }
  .linha:hover { background: var(--ida-surface); }
  .linha.ativa { background: var(--ida-nav-active-bg); }
  .rolagem:focus-visible .linha.ativa { box-shadow: inset 0 0 0 2px var(--ida-nav-active); }
  .linha.vazia { cursor: default; }
  .linha > .l-nome { flex: 1; }
  .linha > .l-icone { flex: none; }
  .guia { flex: none; display: flex; justify-content: flex-end; align-items: center; }
  .seta { width: 20px; height: 20px; display: grid; place-items: center; border-radius: 6px; color: var(--ida-text-muted);
    font-size: 16px; line-height: 1; transition: transform .12s; cursor: pointer; }
  .seta:hover { background: var(--ida-surface-raised); color: var(--ida-text); }
  .seta.aberta { transform: rotate(90deg); }
  .barra-carga { height: 10px; width: 40%; border-radius: 999px; background: var(--ida-line); }
  .nada { color: var(--ida-text-muted); text-align: center; padding: var(--ida-space-5); margin: 0; }
  .detalhes { border-top: 1px solid var(--ida-line); padding: var(--ida-space-3) var(--ida-space-5); display: flex; flex-wrap: wrap;
    gap: var(--ida-space-2) var(--ida-space-4); align-items: center; justify-content: space-between; }
  .d-nome { display: grid; min-width: 0; flex: 1 1 100%; }
  .d-nome strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .d-nome span { color: var(--ida-text-muted); font-size: var(--ida-text-xs); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .detalhes dl { display: flex; gap: var(--ida-space-4); margin: 0; flex: none; }
  .detalhes dt { color: var(--ida-text-muted); font-size: var(--ida-text-xs); }
  .detalhes dd { margin: 0; font-weight: 700; }
  .d-nome .d-nota { color: var(--ida-text); font-style: italic; }
  .classe { display: flex; gap: 6px; flex-wrap: wrap; flex: 1 1 auto; }
  .chip { font-size: var(--ida-text-xs); border-radius: 999px; padding: 3px 10px; background: rgba(255, 255, 255, .06); color: var(--ida-text-muted); white-space: nowrap; }
  .chip.seg-protegido { background: rgba(244, 63, 94, .14); color: #fda4af; }
  .chip.seg-nao-modificar { background: rgba(245, 158, 11, .14); color: var(--ida-safe-attention); }
  .chip.seg-pode-mover { background: rgba(52, 209, 191, .14); color: #5eead4; }
  .etiqueta.protegido { background: rgba(244, 63, 94, .14); color: #fda4af; }
  .porque { flex: 1 1 100%; max-height: 220px; overflow: auto; background: var(--ida-surface); border: 1px solid var(--ida-line); border-radius: 12px; padding: 12px 16px; }
  .porque h3 { margin: 0 0 6px; font-size: var(--ida-text-sm); }
  .porque .herdado { margin: 0 0 8px; color: var(--ida-text-muted); font-size: var(--ida-text-xs); }
  .porque ol { margin: 0; padding-left: 18px; display: grid; gap: 8px; }
  .porque li { display: grid; gap: 2px; font-size: var(--ida-text-sm); }
  .porque .meta { color: var(--ida-text-muted); font-size: var(--ida-text-xs); }
  .mono { font-family: var(--ida-font-mono); font-size: var(--ida-text-xs); color: var(--ida-text-muted); word-break: break-all; }
  .acoes { display: flex; gap: 6px; flex: none; }
  .acoes button { background: var(--ida-surface); border: 1px solid var(--ida-line); border-radius: 999px; padding: 5px 12px; cursor: pointer;
    font-weight: 600; font-size: var(--ida-text-sm); color: var(--ida-text); }
  .acoes button:hover { background: var(--ida-surface-raised); }
  .acoes button[aria-pressed='true'] { background: var(--ida-nav-active-bg); color: var(--ida-nav-active); border-color: transparent; }
  .nota-campo { flex: 1; background: var(--ida-surface); border: 1px solid var(--ida-nav-active); border-radius: 10px; color: var(--ida-text);
    padding: 9px 12px; font: inherit; outline: none; }
  .linha.ignorada { opacity: .55; }
  .etiqueta.nota { background: rgba(125, 150, 255, .16); color: #aab9ff; }
  .bloco.jogo { cursor: default; }
  .bloco.jogo:hover { transform: none; }
  .abrir { margin-top: 6px; justify-self: start; padding: 6px 14px; }
  .apps { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
  .apps li { display: grid; grid-template-columns: 10px minmax(0, 1fr) auto auto; gap: var(--ida-space-3); align-items: center; padding: 8px var(--ida-space-2); border-radius: var(--ida-radius-sm); }
  .apps li:hover { background: var(--ida-surface-raised); }
  .apps strong { white-space: nowrap; }
  .linha-simples { display: flex; justify-content: space-between; align-items: center; gap: var(--ida-space-3); padding: 6px var(--ida-space-2); }
  .arquivos { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
  .arquivos button { width: 100%; display: grid; grid-template-columns: 38px 1fr auto; gap: var(--ida-space-3); align-items: center; text-align: left;
    background: none; border: 0; border-radius: 12px; padding: 6px var(--ida-space-2); cursor: pointer; }
  .arquivos button:hover { background: var(--ida-surface-raised); }
  /* Alto contraste do Windows: sombras e fundos somem; foco, interruptor e barras precisam de contorno. */
  @media (forced-colors: active) {
    .rolagem:focus-visible, .campo:focus-within { outline: 2px solid Highlight; outline-offset: -2px; }
    .rolagem:focus-visible .linha.ativa { outline: 2px solid Highlight; outline-offset: -2px; }
    .rapida input:focus-visible + .chave { outline: 2px solid Highlight; }
    .rapida .chave, .progresso, .barra { border: 1px solid CanvasText; }
    .rapida input:checked + .chave, .progresso > div, .barra > span { forced-color-adjust: none; background: Highlight; }
    .menu button[aria-current='page'] { outline: 1px solid Highlight; }
  }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
  .l-icone { width: 34px; height: 34px; border-radius: 10px; background: rgba(255, 255, 255, .05); display: grid; place-items: center; }
  .l-nome { display: grid; min-width: 0; }
  .l-titulo { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .l-dono { font-size: var(--ida-text-xs); color: var(--ida-text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .l-tecnico { font-family: var(--ida-font-mono); font-size: var(--ida-text-xs); color: var(--ida-text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .etiqueta { font-size: var(--ida-text-xs); border-radius: 999px; padding: 2px 8px; background: rgba(255, 255, 255, .06); color: var(--ida-text-muted); }
  .etiqueta.atencao { background: rgba(245, 158, 11, .14); color: var(--ida-safe-attention); }
  .l-num { display: grid; justify-items: end; }
  .l-num small { color: var(--ida-text-muted); font-size: var(--ida-text-xs); }
  .lado-mapa { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .lado-mapa .mapa { flex: 1; }
  .legenda-mapa { display: flex; flex-wrap: wrap; gap: 4px 6px; padding: var(--ida-space-2) var(--ida-space-2) 0; }
  .legenda-mapa button { display: flex; align-items: center; gap: 6px; background: none; border: 1px solid transparent; border-radius: 999px;
    padding: 3px 10px; color: var(--ida-text-muted); cursor: pointer; font-size: var(--ida-text-xs); font-weight: 600; }
  .legenda-mapa button:hover { background: var(--ida-surface); color: var(--ida-text); }
  .legenda-mapa button[aria-pressed='true'] { border-color: var(--ida-line); background: var(--ida-surface); color: var(--ida-text); }
  .legenda-mapa button.apagada { opacity: .5; }
  .legenda-mapa .texturas { margin-left: auto; border-color: var(--ida-line); }
  .link-legenda { display: flex; align-items: center; gap: var(--ida-space-2); background: none; border: 0; padding: 2px 0; color: inherit; cursor: pointer; font: inherit; }
  .link-legenda:hover { color: var(--ida-text); text-decoration: underline; }
  .legenda .pct { color: var(--ida-text-muted); font-weight: 500; }
  .mudancas { list-style: none; margin: var(--ida-space-3) 0 0; padding: 0; display: grid; gap: 2px; }
  .mudancas li { display: grid; grid-template-columns: 112px minmax(0, 1fr) auto 36px; gap: var(--ida-space-3); align-items: center; padding: 6px var(--ida-space-2); border-radius: var(--ida-radius-sm); }
  .mudancas li:hover { background: var(--ida-surface-raised); }
  .mud-tipo { font-size: var(--ida-text-xs); font-weight: 700; text-transform: uppercase; letter-spacing: .04em; color: var(--ida-text-muted); }
  .mud-tipo.mais { color: var(--ida-text); }
  .mudancas strong { white-space: nowrap; }
  .dup-acoes { display: flex; gap: var(--ida-space-3); }
  .simulacao { list-style: none; margin: var(--ida-space-3) 0; padding: 0; display: grid; gap: var(--ida-space-3); }
  .simulacao > li { border-top: 1px solid var(--ida-line); padding-top: var(--ida-space-3); }
  .simulacao > li:first-child { border-top: 0; padding-top: 0; }
  .sim-topo { display: grid; grid-template-columns: 96px minmax(0, 1fr) auto auto; gap: var(--ida-space-3); align-items: center; }
  .sim-estado { font-size: var(--ida-text-xs); font-weight: 700; text-transform: uppercase; letter-spacing: .04em; }
  .recusado .sim-estado { color: var(--ida-text-muted); }
  .validadores { list-style: none; margin: 6px 0 0; padding: 0 0 0 104px; display: grid; gap: 2px; font-size: var(--ida-text-sm); color: var(--ida-text-muted); }
  .validadores .falhou { color: var(--ida-text); font-weight: 600; }
  .linha-lixeira { display: flex; justify-content: space-between; align-items: center; gap: var(--ida-space-3); }
  .transf h3 { margin: 0 0 2px; font-size: var(--ida-text-md); }
  .transf-topo { display: flex; justify-content: space-between; align-items: flex-start; gap: var(--ida-space-4); }
  .destinos { list-style: none; margin: var(--ida-space-3) 0 0; padding: 0; display: grid; gap: 2px; font-size: var(--ida-text-sm); }
  .destinos .nao { color: var(--ida-text-muted); }
  .passos { margin: var(--ida-space-3) 0 0; padding-left: 20px; display: grid; gap: 4px; font-size: var(--ida-text-sm); }
  .transf .botoes { align-items: center; justify-content: space-between; }
  .confirmar { margin-top: var(--ida-space-4); padding: var(--ida-space-4); border: 1px solid var(--ida-line); border-radius: var(--ida-radius-md); background: var(--ida-surface-raised); }
  .confirmar p { margin: 0 0 6px; }
  .validadores.resultado, .validadores.historico { padding-left: 0; margin-top: var(--ida-space-3); }
  .sub-titulo { font-size: var(--ida-text-md); margin: var(--ida-space-4) 0 0; }
  .botoes { display: flex; gap: var(--ida-space-3); flex-wrap: wrap; margin-top: var(--ida-space-3); }
  .sutil { color: var(--ida-text-muted); font-size: var(--ida-text-sm); }
  .dups { list-style: none; margin: var(--ida-space-3) 0; padding: 0; display: grid; gap: var(--ida-space-3); }
  .dups > li { border-top: 1px solid var(--ida-line); padding-top: var(--ida-space-3); }
  .dups > li:first-child { border-top: 0; padding-top: 0; }
  .dup-topo { display: flex; align-items: center; gap: var(--ida-space-2); margin-bottom: 4px; }
  .dups ul { list-style: none; margin: 0; padding: 0 0 0 18px; display: grid; gap: 2px; }
  .dups ul li { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--ida-space-3); align-items: center; }
  .dicas { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--ida-space-3); }
  .dicas li { display: flex; justify-content: space-between; align-items: flex-start; gap: var(--ida-space-4); padding: var(--ida-space-3) 0; border-top: 1px solid var(--ida-line); }
  .dicas li:first-child { border-top: 0; padding-top: 0; }
  .dicas p { margin: 4px 0 0; color: var(--ida-text-muted); font-size: var(--ida-text-sm); max-width: 70ch; }
  .dicas .link { flex: none; white-space: nowrap; }
  .mapa { position: relative; min-width: 0; min-height: 0; overflow: hidden; margin: var(--ida-space-2); }
  canvas { position: absolute; inset: 0; cursor: pointer; }
  .dica { position: absolute; pointer-events: none; background: rgba(15, 16, 21, .95); border: 1px solid var(--ida-line); border-radius: 10px;
    padding: 8px 12px; display: grid; gap: 2px; font-size: var(--ida-text-sm); box-shadow: 0 8px 24px rgba(0, 0, 0, .4); }
</style>
