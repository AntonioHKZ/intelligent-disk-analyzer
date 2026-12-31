# Plano da Fase 5 — Operações seguras (primeira escrita)

Decisões no [ADR 0015](adr/0015-operacoes-seguras.md) (aceito pelo usuário em 13/12/2026). Regra
da fase: **nenhuma ação sem plano, nenhum plano sem simulação, nenhum item sem os validadores de novo na hora**.
O modo análise continua sendo o padrão.

**Concluída quando** (do roadmap): suíte de ataques (junção, troca de item, arquivo em uso, nuvem) 100%;
fuzzing; revisão de segurança independente; modo análise continua padrão.

## Etapas
### E1 — Plano e simulação (só leitura) ✅ (13/12/2026, sem o usuário; nada é escrito)
- Montar um plano a partir do Explorador, do Diagnóstico e dos duplicados ("adicionar ao plano").
- Simulação com os validadores que só leem (1, 2, 3, 4, 6, 7, 8 do ADR 0015), o ganho honesto e o motivo de
  cada recusa.
- Tela "Plano" com o aviso "simulação: nada será alterado".
- Testes de ataque da simulação: junção no caminho, item trocado, placeholder, protegido, hard link.
- Não depende de aprovação: nada é escrito.
- **Resultado:** `ida_core::plano` (validadores 1, 2, 3, 4, 6, 7 e 8) e `ida_core::vivo` (abre só para ler
  atributos, sem seguir junções e sem baixar da nuvem; capacidade e "remover na hora" da Lixeira pelo Registro).
  Teste de ataque real: a pasta trocada por uma junção depois da análise é recusada. Tela "Plano (simulação)",
  "Ao plano" no Explorador (tecla A) e nos duplicados. Medição em C: (40 itens, 10 ms):
  [medições](medicoes/diagnostico-pc-dev.md#f5-e1--simulação-do-plano-13122026).

### E2 — `ida-exec` e Lixeira ✅ (13/12/2026)
- Crate `ida-exec` com `src/guarded.rs`, entrada em `ALLOWED_WRITERS`, teste de política.
- Mover para a Lixeira com `IFileOperation`, item a item, validadores de novo antes de cada um (incluindo
  "em uso").
- Histórico de execuções na pasta de dados.
- **Resultado:** `crates/ida-exec` (sem dependência de outro crate do projeto; escrita só em `src/guarded.rs`).
  Antes de cada item, o executor confere com o próprio código: lista de lugares que nunca toca, caminho
  absoluto sem curingas e com menos de 260 caracteres, pastas do caminho sem junção e **travadas** (abertas sem
  permitir exclusão) até o fim, item aberto com acesso de exclusão (em uso = pulado), mesmo identificador de
  arquivo, tipo, tamanho e data da simulação, fora da nuvem, Lixeira da unidade que comporta. Depois,
  `SHFileOperationW` com `FOF_ALLOWUNDO` e o aviso do Windows antes de qualquer exclusão definitiva. Testes reais
  (no CI e com `IDA_TESTE_LIXEIRA=1`): arquivo e pasta vão para a Lixeira; alterado, trocado, em uso, inexistente e
  pasta trocada por junção ficam onde estão. No app: "Permitir mover para a Lixeira" (desligado por padrão),
  execução só a partir de uma simulação de menos de 10 minutos com o mesmo plano, confirmação em dois passos,
  resultado de cada item e histórico em `contas\<SID>\operacoes\historico`.

### E3 — Limpezas oficiais do Windows ✅ em parte (13/12/2026)
- **Feito:** esvaziar a Lixeira de uma unidade (`SHEmptyRecycleBinW`, com confirmação própria e o espaço
  medido pela Lixeira antes e depois) e limpar o repositório de componentes (`Dism.exe /Online /Cleanup-Image
  /StartComponentCleanup /NoRestart`, sem `/ResetBase`; o `Dism.exe` vem de `GetSystemDirectoryW`, nunca do
  PATH; espaço liberado medido pelo espaço livre antes e depois). Ambos no histórico.
- **Administrador:** a limpeza do DISM só roda com o programa aberto como administrador. Pelo `ida-broker`
  (pedido fechado de escrita) fica para quando o instalador puser o executável numa pasta protegida (ADR 0004,
  Fase 7): hoje o auxiliar se recusa a pedir elevação a partir de uma pasta que o usuário pode alterar.
- **Fica para depois:** os manipuladores da Limpeza de Disco (`IEmptyVolumeCache`). Exigem interfaces COM que o
  `windows-sys` não traz (escrevê-las à mão, ou o crate `windows`, que é dependência nova) ou gravar no
  Registro da máquina (`StateFlags`), o que o desenho evita.
- **Não testado nesta máquina:** o DISM de verdade (a sessão de desenvolvimento não é administradora; o teste
  confere que sem elevação ele recusa antes de iniciar o programa). Esvaziar a Lixeira é testado só no CI.

### E4 — Suíte de ataques, fuzzing e revisão (em parte, 13/12/2026)
- Ataques automatizados no CI (junção trocada entre simulação e execução, arquivo substituído, arquivo em
  uso, placeholder, Lixeira pequena, hard link), fuzzing do plano, revisão independente.
- **Feito:** ataques reais no CI (junção trocada, arquivo alterado, trocado, em uso, inexistente, offline como
  os da nuvem, caminho longo, Lixeira configurada para remover na hora); alvo de fuzzing `executor` (as regras
  de caminho); `ida-policy` só deixa iniciar programas no auxiliar e no `guarded.rs` do executor, e só o
  `guarded.rs` pode esvaziar a Lixeira.
- **Revisão interna (16/12/2026):** 11 correções, uma grave ([revisao-seguranca.md](revisao-seguranca.md)).
- **Falta:** a revisão de segurança independente (outra pessoa, ou o `/code-review ultra`).
