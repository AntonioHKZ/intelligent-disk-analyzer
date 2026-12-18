// Comandos do núcleo (ADR 0012): a interface só fala com o núcleo por aqui.
import { invoke } from '@tauri-apps/api/core'

export type Unidade = {
  letra: string; rotulo: string; sistema: string
  total: number; livre: number; midia: string; removivel: boolean
}
export type Progresso = {
  fase: 'parado' | 'analisando' | 'concluido' | 'cancelado' | 'falhou'
  metodo: '' | 'win-api' | 'mft' | 'mft-broker' | 'portatil'
  erro: string | null; raiz: string | null
  entradas: number; bytes: number; segundos: number
  /** Quando o índice aberto foi salvo (segundos Unix), se veio de uma análise salva. */
  salva_em: number | null
}
export type Item = {
  id: number; nome: string; pasta: boolean; alocado: number; logico: number
  arquivos: number; atributos: number; tem_filhos: boolean
  /** Anotações do usuário (★ exclusões e notas). */
  ignorado: boolean; nota: string
  /** Confirmação do usuário: é jogo, não é, ou nenhuma. */
  jogo_marcado: boolean | null
  /** Classificação (ADR 0013). */
  categoria: Categoria; seguranca: Seguranca; dono: string | null
  /** A classificação é do próprio item (não herdada). */
  classe_propria: boolean
}
export type Categoria = 'sistema' | 'programa' | 'jogo' | 'componente' | 'usuario' | 'cache' | 'desenvolvimento' | 'desconhecido'
export type Seguranca = 'protegido' | 'nao-modificar' | 'revisar' | 'pode-mover'
export type Motivo = { camada: 'embutida' | 'usuario' | 'provedor' | 'regra' | 'heuristica'; confianca: 'alta' | 'media' | 'baixa'; texto: string; fonte: string }
export type Porque = { categoria: Categoria; seguranca: Seguranca; dono: string | null; herdado_de: [number, string] | null; motivos: Motivo[] }
export type Pagina = { total: number; alocado: number; itens: Item[] }
export type Retangulo = {
  id: number; x: number; y: number; w: number; h: number
  nome: string; alocado: number; pasta: boolean; tem_filhos: boolean
  /** Categoria (ADR 0013); "outros" no retângulo dos itens menores. */
  categoria: Categoria | 'outros'
}
export type Ordem = 'alocado' | 'logico' | 'arquivos' | 'nome'
export type Achado = Item & { pai: number; pasta_de: string }
export type LinhaArvore = Item & {
  nivel: number; posicao: number; irmaos: number; aberta: boolean
  topo: number; pai: number; pai_alocado: number
}
export type EstadoArvore = { total: number; alocado: number; posicao: number | null }
export type Busca = { encontrados: number; itens: Achado[] }
export type Tipo = 'tudo' | 'pastas' | 'arquivos'
export type Rapida = { modo: 'elevado' | 'broker' | 'indisponivel'; motivo: string | null }
export type Anotacao = { ignorado: boolean; nota: string; jogo_marcado: boolean | null }
export type SaveJogo = { pasta: string; tamanho: number | null; como: string; salva_em: number | null }
export type ModJogo = { pasta: string; oque: string; como: string; tamanho: number | null; salva_em: number | null }
export type Jogo = {
  nome: string; launcher: string; id: string; tipo: 'jogo' | 'app' | 'compartilhado'; pasta: string
  via: string | null; confianca: 'alta' | 'media' | 'baixa'; saves: SaveJogo[]; mods: ModJogo[]
  tamanho_declarado: number | null; ultimo_uso: number | null
  no: number | null; pai: number | null; tamanho_indice: number | null; extras: number; fonte: string
}
export type Ponto = { unix: number; usado: number; total: number; entradas: number }

export type Bloco = { no: number; pai: number | null; pasta: string; categoria: Categoria; seguranca: Seguranca; dono: string | null; oque: string; tamanho: number }
export type Resumo = { total: number; categorias: [Categoria, number][]; blocos: Bloco[]; lixeira: [number, number] | null }
export type Aplicativo = { nome: string; categoria: Categoria; seguranca: Seguranca; oque: string; tamanho: number; pastas: Bloco[] }
export type Mudanca = { tipo: 'cresceu' | 'diminuiu' | 'novo' | 'removido'; pasta: string; no: number | null; pai: number | null; e_pasta: boolean; antes: number; depois: number }
export type Mudancas = { desde: number; antes: number; depois: number; itens: Mudanca[] }
export type Alerta = {
  tipo: 'maior-que-declarado' | 'acima-do-esperado' | 'crescimento-rapido' | 'dados-sem-dono' | 'arquivo-antigo'
  no: number | null; pai: number | null; pasta: string; medido: number; referencia: number | null
  rotulo: string; fonte: string; dias: number | null
}
export type GrupoDup = { categoria: Categoria; tamanho: number; recuperavel: number; arquivos: { no: number; pai: number | null; pasta: string }[] }
export type EstadoDup = {
  fase: 'parado' | 'procurando' | 'pronto' | 'cancelado' | 'falhou'
  candidatos: number; etapa: number; feitos: number; total: number; bytes_lidos: number; bytes_total: number
  grupos: GrupoDup[]; quantos_grupos: number; recuperavel: number; ilegiveis: number; erro: string | null
}
export type ItemSimulado = { no: number; pai: number | null; pasta: string; e_pasta: boolean; ok: boolean; ganho: number; checagens: { n: number; ok: boolean; nota: string }[] }
export type Executado = { no: number; pasta: string; feito: boolean; motivo: string; bytes: number }
export type Execucao = { quando: number; feitos: number; pulados: number; bytes: number }
export type LixeiraUnidade = { letra: string; bytes: number; itens: number }
export type Componentes = { fase: 'parado' | 'limpando' | 'pronto' | 'falhou'; liberado: number | null; reiniciar: boolean; erro: string | null; elevado: boolean }
export type Transferencia = {
  nome: string; launcher: string; pasta: string; no: number; pai: number | null; tamanho: number
  fluxo: 'oficial' | 'reinstalar' | 'localizar' | 'copia'; passos: string[]
  destinos: { letra: string; livre: number; cabe: boolean; nota: string | null; midia: string }[]
}
export type EstadoCopia = { fase: 'parado' | 'copiando' | 'pronto' | 'falhou'; origem: string; destino: string; total: number; feitos: number; arquivos: number; origem_na_lixeira: boolean; motivo: string | null }
export type PastaConhecida = { nome: string; caminho: string; tamanho: number | null; no: number | null; pai: number | null; passos: string[]; destinos: Transferencia['destinos'] }
export type Atualizacao = { versao: string | null; notas: string; tamanho: number; procurar: boolean; ultima: number; erro: string | null; instalado: boolean }
export type PacoteInfo = { versao: number; nome: string; data: string; regras: number }
export type RegrasEstado = {
  ativa: PacoteInfo
  origem: 'embutido' | 'baixado'
  embutida: PacoteInfo
  guardadas: { versao: number; pacote: PacoteInfo | null; problema: string | null }[]
  atualizar: boolean
  fixar: number | null
  ultima: number
  erro: string | null
  procurando: boolean
}
export const OUTROS = 4294967295

export const api = {
  unidades: () => invoke<Unidade[]>('listar_unidades'),
  rapida: () => invoke<Rapida>('analise_rapida'),
  ultima: (unidade: string) => invoke<{ unix: number } | null>('ultima_analise', { unidade }),
  abrirUltima: (unidade: string) => invoke<void>('abrir_ultima', { unidade }),
  analisar: (unidade: string, rapida: boolean) => invoke<void>('iniciar_analise', { unidade, rapida }),
  progresso: () => invoke<Progresso>('progresso'),
  cancelar: () => invoke<void>('cancelar'),
  filhos: (no: number, ordemPor: Ordem, inicio: number, quantidade: number) =>
    invoke<Pagina>('filhos', { no, ordemPor, inicio, quantidade }),
  arvore: (no: number, ordemPor: Ordem, foco: number | null) =>
    invoke<EstadoArvore>('arvore', { no, ordemPor, foco }),
  arvoreLinhas: (inicio: number, quantidade: number) =>
    invoke<LinhaArvore[]>('arvore_linhas', { inicio, quantidade }),
  arvoreAbrir: (no: number, aberta: boolean) => invoke<EstadoArvore>('arvore_abrir', { no, aberta }),
  posicao: (no: number, ordemPor: Ordem, filho: number) =>
    invoke<number | null>('posicao', { no, ordemPor, filho }),
  buscar: (no: number, texto: string, tipo: Tipo, minimo: number, categoria: Categoria | '' = '') =>
    invoke<Busca>('buscar', { no, texto, tipo, minimo, categoria: categoria || null }),
  resumo: () => invoke<Resumo>('resumo'),
  mudancas: () => invoke<Mudancas | null>('mudancas'),
  alertas: () => invoke<Alerta[]>('alertas'),
  duplicadosIniciar: () => invoke<void>('duplicados_iniciar'),
  duplicadosEstado: () => invoke<EstadoDup>('duplicados_estado'),
  duplicadosCancelar: () => invoke<void>('duplicados_cancelar'),
  planoAlternar: (no: number) => invoke<number[]>('plano_alternar', { no }),
  planoItens: () => invoke<number[]>('plano_itens'),
  planoLimpar: () => invoke<void>('plano_limpar'),
  planoSimular: () => invoke<ItemSimulado[]>('plano_simular'),
  planoExecutar: () => invoke<Executado[]>('plano_executar'),
  operacoesEstado: () => invoke<boolean>('operacoes_estado'),
  operacoesPermitir: (sim: boolean) => invoke<boolean>('operacoes_permitir', { sim }),
  operacoesHistorico: () => invoke<Execucao[]>('operacoes_historico'),
  lixeiras: () => invoke<LixeiraUnidade[]>('lixeiras'),
  lixeiraEsvaziar: (unidade: string) => invoke<number>('lixeira_esvaziar', { unidade }),
  componentesEstado: () => invoke<Componentes>('componentes_estado'),
  componentesLimpar: () => invoke<void>('componentes_limpar'),
  transferencias: () => invoke<Transferencia[]>('transferencias'),
  transferenciaCopiar: (no: number, destino: string) => invoke<void>('transferencia_copiar', { no, destino }),
  transferenciaEstado: () => invoke<EstadoCopia>('transferencia_estado'),
  transferenciaCancelar: () => invoke<void>('transferencia_cancelar'),
  atualizacao: () => invoke<Atualizacao>('atualizacao_estado'),
  atualizacaoAjustar: (procurar: boolean) => invoke<Atualizacao>('atualizacao_ajustar', { procurar }),
  atualizacaoProcurar: () => invoke<Atualizacao>('atualizacao_procurar'),
  atualizacaoInstalar: () => invoke<void>('atualizacao_instalar'),
  sobre: () => invoke<{ versao: string; pasta_programa: string; pasta_dados: string; administrador: boolean }>('sobre'),
  pastasConhecidas: () => invoke<PastaConhecida[]>('pastas_conhecidas'),
  ultimoDownload: () => invoke<{ seq: number; ok: boolean; arquivo: string }>('ultimo_download'),
  aplicativos: () => invoke<Aplicativo[]>('aplicativos'),
  trilha: (no: number) => invoke<[number, string][]>('trilha', { no }),
  anotar: (no: number, ignorado: boolean, nota: string, jogo: boolean | null) =>
    invoke<Anotacao>('anotar', { no, ignorado, nota, jogo }),
  jogos: () => invoke<Jogo[]>('jogos'),
  porque: (no: number) => invoke<Porque>('porque', { no }),
  regras: () => invoke<RegrasEstado>('regras_estado'),
  regrasAjustar: (atualizar: boolean, fixar: number | null) => invoke<RegrasEstado>('regras_ajustar', { atualizar, fixar }),
  regrasProcurar: () => invoke<RegrasEstado>('regras_procurar'),
  historico: (unidade: string) => invoke<Ponto[]>('historico', { unidade }),
  treemap: (no: number, largura: number, altura: number) =>
    invoke<Retangulo[]>('treemap', { no, largura, altura }),
}

// Atributos do índice (ida_index::flags)
export const ATRIB = { ACESSO_NEGADO: 1 << 6, NUVEM: 1 << 5, REPARSE: 1 << 1 }
