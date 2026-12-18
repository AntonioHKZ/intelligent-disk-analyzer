// Nomes compreensíveis para itens conhecidos do Windows na raiz da unidade.
// Só apresentação: a identificação de verdade (jogos, apps, segurança) é da Fase 3.
const RAIZ: Record<string, { nome: string; dica: string }> = {
  'windows': { nome: 'Sistema Windows', dica: 'Arquivos do próprio Windows' },
  'users': { nome: 'Usuários', dica: 'Documentos, downloads, área de trabalho e dados dos apps' },
  'program files': { nome: 'Programas', dica: 'Aplicativos instalados (64 bits)' },
  'program files (x86)': { nome: 'Programas (32 bits)', dica: 'Aplicativos instalados (32 bits)' },
  'programdata': { nome: 'Dados dos programas', dica: 'Configurações e caches compartilhados pelos apps' },
  'hiberfil.sys': { nome: 'Arquivo de hibernação', dica: 'Usado pelo Windows para hibernar e iniciar rápido' },
  'pagefile.sys': { nome: 'Memória virtual', dica: 'Extensão da memória RAM no disco' },
  'swapfile.sys': { nome: 'Memória virtual (apps)', dica: 'Usado por aplicativos da Microsoft Store' },
  '$recycle.bin': { nome: 'Lixeira', dica: 'Arquivos apagados que ainda ocupam espaço' },
  'system volume information': { nome: 'Pontos de restauração', dica: 'Cópias de segurança do sistema (leitura exige administrador)' },
  'steamlibrary': { nome: 'Biblioteca Steam', dica: 'Jogos instalados pela Steam' },
  'riot games': { nome: 'Riot Games', dica: 'Jogos da Riot' },
  'recovery': { nome: 'Recuperação', dica: 'Ferramentas de recuperação do Windows' },
  'perflogs': { nome: 'Registros de desempenho', dica: 'Relatórios de diagnóstico do Windows' },
}

export function amigavel(nome: string, raiz: boolean): { nome: string; dica: string | null } {
  const r = raiz ? RAIZ[nome.toLowerCase()] : undefined
  return r ? { nome: r.nome, dica: r.dica } : { nome, dica: null }
}

// Paleta de visualização sem significado de categoria (as cores de categoria do
// ADR 0009 ficam para a Fase 3; o violeta é só da marca).
export const CORES = ['#34d1bf', '#5b8def', '#38bdf8', '#2ec4b6', '#7d96ff', '#4fb3a9', '#6aa7ff', '#8fb8d8']
export const COR_OUTROS = '#3a3d4a'

// Classificação (ADR 0013): nomes para o usuário.
export const CATEGORIA: Record<string, string> = {
  sistema: 'Sistema',
  programa: 'Programa',
  jogo: 'Jogo',
  componente: 'Componente compartilhado',
  usuario: 'Seus arquivos',
  cache: 'Cache e temporários',
  desenvolvimento: 'Desenvolvimento',
  desconhecido: 'Desconhecido',
}
export const SEGURANCA: Record<string, string> = {
  protegido: 'Protegido',
  'nao-modificar': 'Não recomendado modificar',
  revisar: 'Revisar',
  'pode-mover': 'Pode ser movido',
}
export const CAMADA: Record<string, string> = {
  embutida: 'Proteção embutida',
  usuario: 'Sua confirmação',
  provedor: 'Provedor',
  regra: 'Regra',
  heuristica: 'Heurística',
}
export const CONFIANCA: Record<string, string> = { alta: 'confiança alta', media: 'confiança média', baixa: 'confiança baixa' }

/** Ordem das categorias na interface: Componente logo depois de Programa,
 * que tem a mesma cor (a ordem das cores na barra é a validada). */
export const ORDEM_CATEGORIAS = ['sistema', 'programa', 'componente', 'jogo', 'usuario', 'cache', 'desenvolvimento', 'desconhecido'] as const

export type Textura = 45 | 135 | 'x'
/** Textura opcional por categoria, escolhida para separar os pares que se
 * confundem num mosaico com daltonismo (jogo × cache, seus arquivos ×
 * desenvolvimento, programa × desenvolvimento, programa × seus arquivos). */
export const TEXTURA: Record<string, Textura | undefined> = { usuario: 135, cache: 135, desenvolvimento: 45 }
/** Sempre visível: Componente tem a cor de Programa e se distingue pela hachura. */
export const TEXTURA_SEMPRE: Record<string, Textura | undefined> = { componente: 'x' }

/** Textura de uma categoria, com as texturas opcionais ligadas ou não. */
export const texturaDe = (c: string, ligadas: boolean) => TEXTURA_SEMPRE[c] ?? (ligadas ? TEXTURA[c] : undefined)

/** Cor de uma categoria (variáveis do tema em tokens.css). */
export function corCategoria(c: string) {
  return `var(--ida-cat-${c in CATEGORIA || c === 'outros' ? c : 'desconhecido'})`
}

/** O mesmo, resolvido para o canvas. */
export function corCategoriaResolvida(c: string, estilo: CSSStyleDeclaration) {
  return estilo.getPropertyValue(`--ida-cat-${c in CATEGORIA || c === 'outros' ? c : 'desconhecido'}`).trim() || '#5d6170'
}
