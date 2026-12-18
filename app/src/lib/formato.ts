// Tamanhos em base 10 (como o Explorador do Windows mostra GB de disco), vírgula decimal.
export function tamanho(b: number): string {
  const u = ['B', 'KB', 'MB', 'GB', 'TB']
  let v = b, i = 0
  while (v >= 1000 && i < u.length - 1) { v /= 1000; i++ }
  const casas = i === 0 ? 0 : v < 10 ? 2 : v < 100 ? 1 : 0
  return `${v.toFixed(casas).replace('.', ',')} ${u[i]}`
}
export const numero = (n: number) => n.toLocaleString('pt-BR')
