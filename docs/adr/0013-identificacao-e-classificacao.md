# ADR 0013 — Identificação e classificação (Fase 3)

**Estado:** aceito em 12/12/2026. Aplica os ADRs 0003, 0005, 0006 e 0010.

## Contexto
A Fase 3 transforma "pastas e tamanhos" em "o que é cada coisa": jogos, programas, partes do Windows,
dados do usuário, caches. Errar aqui é o maior risco do produto: um item do sistema apresentado como
"pode remover" vira, na Fase 5, uma remoção perigosa. Por isso a classificação precisa ser explicável,
testável sem o computador de quem desenvolve e conservadora quando não tem certeza.

## Decisão

### Três crates, com papéis separados
| Crate | Papel | E/S |
|---|---|---|
| `ida-identify` | **Provedores**: leem manifestos de launchers, o Registro e pacotes MSIX e produzem *alegações* ("esta pasta é o jogo X, segundo o arquivo Y") | só leitura, por uma interface `Fontes` (arquivos e Registro) que os testes substituem por dados em memória |
| `ida-rules` | **Pacotes de regras** (ADR 0005): formato, leitura, verificação da assinatura Ed25519, pacote embutido | nenhuma (recebe bytes) |
| `ida-classify` | **Decisão**: junta índice, alegações, regras e confirmações do usuário e dá a cada nó uma classificação com o motivo | nenhuma (função pura) |

O `ida-core` chama os três depois de cada análise, numa thread, e guarda o resultado ao lado do índice.

### Modelo
- **Categoria:** Sistema, Programa, Jogo, Componente compartilhado, Dados do usuário, Cache e temporários,
  Desenvolvimento, Desconhecido.
- **Segurança** (só rótulo nesta fase; nenhuma ação até a Fase 5): Protegido, Não recomendado modificar,
  Pode ser movido, Revisar. **Não existe "seguro para remover" na Fase 3.**
- **Dono:** o produto a que o item pertence (ex.: "Cyberpunk 2077 · Steam"), quando conhecido.
- **Motivo:** a lista de evidências que levou à classificação, cada uma com fonte verificável (arquivo e campo,
  chave do Registro, regra do pacote e versão) e confiança (alta, média, baixa). É o que o painel
  "Por que essa classificação?" mostra.

### Precedência (quem vence um conflito)
1. **Proteções embutidas no binário** (Windows, raiz de Arquivos de Programas, `ProgramData\Microsoft`,
   lixeira, pontos de restauração, arquivos de paginação e hibernação, pastas de outros usuários). Nada as rebaixa.
2. **Confirmação do usuário** ("é um jogo", "não é um jogo"), guardada na pasta de dados como as anotações.
3. **Provedores de confiança alta** (launchers suportados, entradas de desinstalação com pasta de instalação).
4. **Regras do pacote assinado** (proteções extras, "grande, mas esperado", desenvolvimento).
5. **Heurísticas** (assinatura de motor, catálogo local, Game Bar), confiança média ou baixa.
6. **Desconhecido**: quando nada acima se aplica, o item aparece como desconhecido, nunca como adivinhação.

Conflitos não são escondidos: a evidência perdedora aparece no motivo ("o Steam diz que é o jogo X; a pasta
também tem uma entrada de desinstalação de Y").

### Regras de segurança da classificação
- A herança é de cima para baixo: o que está dentro de um item Protegido é Protegido.
- Um provedor nunca marca nada fora da pasta que o próprio manifesto declara; caminhos são normalizados
  (maiúsculas, `\\?\`, barras) e junções não são seguidas.
- Itens com acesso negado, na nuvem ou com links ficam no máximo em "Revisar".
- Teste de propriedade no CI: para índices e alegações gerados aleatoriamente, **nenhum item protegido sai
  com segurança diferente de Protegido** e nenhum item recebe "Pode ser movido" sem evidência de confiança alta.

### Leitura do sistema
- Provedores só leem. O `ida-policy` passa a recusar APIs de escrita no Registro (`RegSetValue*`,
  `RegCreateKey*`, `RegDelete*`, `RegSaveKey`, `RegRestoreKey`) em todo o workspace, além das de arquivo.
- Caminhos de launchers vêm do Registro ou dos próprios arquivos de configuração, nunca de caminhos
  padrão fixos (nesta máquina de teste, o Steam fica fora do caminho padrão).
- Formatos de terceiros (VDF/ACF do Steam, YAML da Riot, JSON da Epic) são lidos por intérpretes pequenos,
  com limites de tamanho e alvos de fuzzing, como o da MFT.
- Nada na Fase 3 acessa a rede, exceto a atualização de regras do ADR 0005, que fica para o fim da fase.

### Desempenho
A classificação de C: (≈2 milhões de entradas) termina em menos de 2 s depois da análise, sem travar a
interface; as regras de caminho usam uma árvore de prefixos, não uma busca por item.

## Consequências
- Novas dependências diretas, aprovadas: `serde_json` (manifestos da Epic), `toml` (pacotes de regras) e
  `ed25519-dalek` (assinatura).
- Os pacotes de regras são publicados nas **Releases do GitHub** do próprio repositório (manifesto público +
  pacote assinado); o app só faz `GET` desses dois arquivos (ADR 0005).
- Cada provedor vem com dados de teste sintéticos (manifestos e Registro em memória), então o CI testa todos
  os launchers sem tê-los instalados; a precisão real é medida na matriz de máquinas (`docs/plano-f3.md`).
- A interface ganha categorias com cor e significado (Fase 2 deixou as cores do treemap só separando blocos).
