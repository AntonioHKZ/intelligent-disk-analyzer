# Como funcionam as atualizações

O programa tem duas coisas que podem ser atualizadas, de jeitos diferentes:

| O quê | Situação | Com que frequência |
|---|---|---|
| **Regras de identificação** (que pasta é cache, o que é "grande, mas esperado"...) | Pronto (Fase 3, etapa 6) | Quando houver regras novas, sem trocar o programa |
| **O próprio programa** | Pronto (Fase 7, ADR 0017); canal publicado em 18/12/2026 | A cada versão nova do programa |

---

## Parte 1 — Em linguagem simples

### As regras
Pense nas regras como um **dicionário** que o programa consulta para reconhecer pastas: "esta é a pasta
de shaders da NVIDIA, ela se recria sozinha"; "o WinSxS é grande, mas é normal". O programa já vem com um
dicionário dentro dele. De vez em quando podemos publicar um dicionário mais novo, com pastas que ele ainda
não conhecia.

1. **Uma vez por dia**, alguns segundos depois de você abrir o programa, ele pergunta ao site do GitHub se
   há um dicionário mais novo. Ele só **pergunta e baixa**: não conta nada sobre você, sobre o seu computador
   nem sobre os seus arquivos.
2. Se houver, ele baixa e **confere a assinatura**. Funciona como um lacre: só quem tem a chave guardada
   pelo projeto consegue fazer um lacre válido. Se alguém mexer em uma única letra do arquivo, no caminho
   ou depois, o lacre não confere e o arquivo é ignorado.
3. Cada dicionário tem um **número de versão que só cresce**. O programa nunca aceita um número menor ou
   igual ao que já tem, então ninguém consegue empurrar de volta um dicionário velho.
4. Ele guarda os **3 dicionários mais novos**. Se um deles der problema, você escolhe na tela inicial outro
   para usar (inclusive o que veio dentro do programa). Também dá para **desligar** a busca automática ou
   apertar **"Procurar agora"**.
5. A cada vez que o programa abre, ele **confere o lacre de novo**: os dicionários ficam numa pasta que você
   pode alterar, então ele não confia no que já baixou sem conferir.
6. Um dicionário novo vale **a partir da próxima análise**. E nenhum dicionário consegue liberar algo que o
   programa protege por conta própria (como a pasta do Windows): ele só pode acrescentar explicações e
   proteções.

Desde 18/12/2026 os canais estão publicados (Releases `regras` e `app`); a versão 1 das regras é a mesma que vem no
programa.
O programa continua usando o dicionário que veio dentro dele.

### O programa
1. **Uma vez por dia**, ele pergunta ao GitHub se há versão nova. Só **avisa**, no cartão "Sobre" da tela
   inicial: nada é baixado nem instalado sem você clicar. Dá para desligar.
2. O aviso tem lacre, com **outra chave**, separada da chave das regras. Aviso sem lacre válido é ignorado.
3. Quando você clica em "Baixar e instalar", o programa baixa o instalador e confere se ele é **exatamente** o
   arquivo anunciado. Se mudou um único bit, não abre.
4. O programa fecha, o Windows pede a confirmação de administrador (a pasta do programa é protegida) e o
   programa reabre na versão nova. Suas análises e ajustes ficam.

---

## Parte 2 — Técnico

### Pacote de regras (`ida-rules`, `ida-core::regras`, `ida-core::rede`; ADR 0005)

**Formato e versão.** TOML com `formato = 1`, `versao` (inteiro > 0, monotônico), `nome`, `data` e `[[regra]]`.
Validação total na leitura: `seguranca = "pode-mover"` é recusado, nomes e caminhos sem separadores nem
`..`, limites de 1 MB e 5 000 regras. O pacote embutido entra no binário por `include_str!`.

**Assinatura.** Ed25519 (`ed25519-dalek` 2.1, `verify_strict`) sobre
`b"intelligent-disk-analyzer/regras/v1\n" || bytes_do_pacote`. O prefixo de contexto impede reaproveitar
uma assinatura feita para outro fim. A verificação acontece **antes** de o TOML ser interpretado: bytes não
autenticados nunca chegam ao parser. Chave pública em `ida_rules::sign::PUBLIC_KEY`; a privada fica fora do
repositório (`*.chave` no `.gitignore`) e não vai para o CI.

**Canal.** Release `regras` do repositório no GitHub:

```
GET https://github.com/<dono>/<repo>/releases/download/regras/manifesto.json   (≤ 16 KB)
GET https://github.com/<dono>/<repo>/releases/download/regras/regras-<v>.toml  (≤ 1 MB)
```

O manifesto (JSON, sem assinatura) tem `formato`, `versao`, `pacote`, `tamanho` e `assinatura` (hex). Ele é
só um ponteiro: `pacote` precisa ser exatamente `regras-<versao>.toml` e o endereço é montado ao lado do
manifesto, então o manifesto não consegue apontar para outro host. O pacote baixado precisa ter o `tamanho`
anunciado, a assinatura válida e a `versao` interna igual à anunciada.

**Transporte.** WinHTTP (`windows-sys`, sem crate HTTP): só `https://`, TLS 1.2/1.3, certificado validado
pelo Windows, proxy do sistema, redirecionamento HTTPS→HTTP recusado, cookies desligados, limite de bytes
na leitura, timeouts. Nenhum cabeçalho identificador além do User-Agent com a versão do app.

**Anti-rollback.** Só baixa se `manifesto.versao > max(embutido.versao, versões guardadas válidas)`.

**Armazenamento.** `contas\<SID>\regras\regras-<v>.toml` + `regras-<v>.assinatura` (gravação atômica pelo
`DataDir`, ADR 0010); poda mantém as 3 maiores versões. `contas\<SID>\regras\ajustes.txt` guarda `atualizar`,
`fixar`, `ultima` (Unix) e `erro`.

**Seleção a cada carregamento.** `regras::stored` relê e reverifica cada arquivo guardado (assinatura e
`versao` = número no nome). `regras::choose`: a versão fixada, se existir e conferir; senão, a maior entre
o embutido e as guardadas válidas. O resultado vai para `ida_rules::set_active` e vale para as
classificações seguintes. Arquivo alterado em disco → assinatura falha → cai para a próxima válida ou o
embutido.

**Agendamento.** Thread iniciada 5 s após abrir; roda se `atualizar` e `agora − ultima ≥ 24 h`. "Procurar
agora" roda em `spawn_blocking`, com uma busca por vez.

**Garantia de segurança.** As proteções embutidas (`ida-classify::builtin`) ficam acima de qualquer regra
e um subárvore protegido nunca é afrouxado. Um pacote, mesmo bem assinado, só acrescenta.

**Publicação.** `docs/publicar-regras.md` (ferramenta `ida-regras`: `chave`, `publica`, `assinar`,
`conferir`; só escreve na saída padrão).

**Testes.** Unitários (pacote adulterado, chave errada, assinatura sem contexto, manifesto apontando para
outro host ou mentindo versão e tamanho), integração com servidor simulado (3 versões, fixar, arquivo
alterado na pasta de dados) e fuzzing do manifesto e da verificação.

### Atualização do programa (`ida-rules::release`, `ida-core::atualizacao`, `ida-exec`; ADR 0017)

**Anúncio.** `releases/download/app/atualizacao.json` (≤ 64 KB): `{"anuncio": "<JSON em texto>", "assinatura":
"<hex>"}`. A assinatura Ed25519 cobre `b"intelligent-disk-analyzer/app/v1\n" || anuncio` e é conferida antes de
interpretar o conteúdo: `formato`, `versao`, `tamanho` (≤ 100 MB), `sha256` e `notas` (texto puro). Ao contrário do
manifesto das regras, o anúncio é assinado inteiro, porque o instalador não é interpretado por nós.

**Versões.** Só `a.b.c` e `a.b.c-beta.n`, com uma única escrita possível. O nome do instalador é montado a partir
da versão, ao lado do anúncio: o anúncio não escolhe endereço nem caminho.

**Versão antiga.** Só vale anúncio maior que a versão em uso e que o já guardado em
`contas\<SID>\atualizacao\anuncio.json`, conferido de novo a cada leitura. Quem controla a rede ainda pode **esconder** uma
versão nova (o programa não tem como saber), mas não pode instalar uma velha.

**Instalação.** `ida_exec::start_installer` abre o arquivo sem permitir escrita nem troca, confere o SHA-256 e, com
a alça ainda aberta, chama `ShellExecuteEx("runas", "/P /UPDATE /R")`. Arquivos estranhos na pasta do download
saem antes. Recusado se o programa não veio do instalador ou se há cópia ou limpeza em andamento.

**Limites conhecidos.** O instalador roda elevado a partir da pasta de dados, que o usuário altera: um programa
malicioso já em execução na conta poderia tentar pôr uma DLL ao lado dele no último instante, como em qualquer
instalador aberto de Downloads. Sem a assinatura de código, o UAC mostra "editor desconhecido".

**Publicação.** [publicar-app.md](publicar-app.md).

**Testes.** Anúncio adulterado, chave errada, limites, ordem das versões, anúncio velho servido de novo, anúncio
trocado na pasta de dados, instalador trocado (recusado antes do UAC) e fuzzing. O CI do instalador confere que a
atualização fica na mesma pasta, com os dados e as permissões. O caminho completo (baixar, UAC, reabrir) só pode
ser testado com uma versão publicada.
