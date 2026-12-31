# Testes manuais no app real

O que os testes automáticos e o navegador com dados simulados **não** cobrem. Marque o que já foi feito.
A Fase 7 (primeira seção) usa o **instalador**. Para as outras, também serve o app compilado: feche o app,
rode `cargo build --release -p ida-app -p ida-broker` e abra
`target\release\ida-app.exe`.

## Instalação e distribuição (Fase 7)
O instalador sai do CI: aba Actions → última execução com o job `instalador` → Artifacts → `instalador`. A cópia
instalada começa sem análises: os dados da cópia compilada ficam em `target\release\data`.

**Instalar**
- [ ] O Windows avisa "editor desconhecido" (ainda não há assinatura) e pede administrador.
- [ ] A pasta sugerida é `D:\Intelligent Disk Analyzer`. O ícone é o computador roxo, também no Menu Iniciar.
- [ ] O app abre; o cartão "Sobre" mostra a versão, a pasta do programa e a dos dados.

**Recursos de administrador, sem abrir o app como administrador** (nunca rodaram de verdade)
- [ ] Ligar "Análise rápida (MFT)" e analisar C:. O Windows pede administrador **uma vez** e a análise é rápida.
- [ ] Responder "Não" a esse pedido: o app explica e continua funcionando.
- [ ] (Opcional, demora minutos, não tem volta) Plano → "Limpar com o DISM".

**Versão nova**
- [ ] Sobre → "Procurar versão nova": diz "em dia".
- [ ] Desligar "Procurar versão nova do programa uma vez por dia", fechar e abrir: continua desligado.
- [ ] Rodar o mesmo instalador de novo por cima: mesma pasta sugerida, e as análises continuam lá.
- [ ] Vindo da 0.1.0-beta.1: depois de atualizar, as análises e notas continuam, e a pasta `data` some.
- [ ] (Se houver outra conta no computador) o programa abre nela, começa vazio e não mostra as suas análises.

**Desinstalar** (Configurações → Aplicativos instalados)
- [ ] Pergunta se apaga os dados. Com "Não", sobra só a pasta `contas`.

**Textos:** [guia](guia.md) e [privacidade](privacidade.md): algo confuso ou que não bate com o app?

## Análise e navegação (Fases 1 e 2)
- [ ] Analisar C: e D: sem administrador; depois, abrir como administrador e ligar "Análise rápida (MFT)".
- [ ] Na tela inicial, "Abrir análise de há X" abre a análise salva na hora.
- [ ] Com o Narrador do Windows (Ctrl+Win+Enter), navegar pelo Explorador com as setas.

## Identificação (Fase 3)
- [ ] Jogos: os da Epic aparecem.
- [ ] Jogos: os mods dentro das pastas dos jogos, em AppData e nos gerenciadores de mods de outra unidade.
- [ ] Aplicativos: a lista faz sentido (nada importante faltando, nada estranho).
- [ ] Explorador: o mapa colorido por categoria; clicar numa categoria da legenda a destaca; "Texturas".
- [ ] Busca com o filtro "Categoria".
- [ ] Tela inicial → Regras de identificação → "Procurar agora": deve dizer que está em dia.

## Diagnóstico (Fase 4)
- [ ] Painel: "Para onde foi o espaço" por categoria e "O que chama atenção".
- [ ] Painel: "O que mudou desde a última análise" (aparece a partir da segunda análise da mesma unidade).
- [ ] Diagnóstico → Alertas: algum parece errado? (falsos positivos são o principal a revisar)
- [ ] Diagnóstico → Procurar duplicados; testar também "Cancelar".
- [ ] Diagnóstico → Relatório: baixar HTML e CSV. A mensagem "Salvo na pasta Downloads: …" aparece? O CSV
      abre certo no Excel? O HTML mostra `%USERPROFILE%` no lugar do nome de usuário?

## Operações (Fase 5)
- [ ] Plano: adicionar itens com a tecla A no Explorador e com "Ao plano" nos duplicados; "Simular".
- [ ] Ligar "Permitir mover itens do plano para a Lixeira", simular, mover **algo pequeno e sem importância**,
      conferir na Lixeira do Windows e restaurar de lá.
- [ ] Histórico de operações aparece depois.
- [ ] (Opcional, definitivo) Esvaziar a Lixeira de uma unidade.
- [ ] (Opcional, demora minutos) Abrir o app como administrador → Plano → "Limpar com o DISM".

## Transferências (Fase 6)
- [ ] A lista mostra destinos e passos que conferem com os launchers (Steam, Riot, Epic).
- [ ] Se aparecer um jogo "Sem launcher" pequeno: "Copiar para D: e conferir…", depois abrir o jogo pela
      pasta `D:\Jogos\…`. Testar também "Cancelar" no meio de uma cópia.
      A conferência agora lê do disco, e não da memória: em HD, a cópia demora mais que antes.

## Limpeza
- [ ] Apagar a pasta vazia `D:\ida-teste-copia-tmp` (sobrou dos testes; o Claude Code não pôde removê-la).
- [ ] Esvaziar da Lixeira os itens de teste `a.bin` e `pasta` (sobra dos testes do executor).
