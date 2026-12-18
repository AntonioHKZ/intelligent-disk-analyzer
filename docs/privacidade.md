# Privacidade

**Em uma frase:** a análise acontece no seu computador, e nada sobre os seus arquivos sai dele.

## O que o programa lê
- Nomes, tamanhos, datas e atributos dos arquivos das unidades que você manda analisar.
- Configurações dos launchers e a lista de programas instalados (arquivos e Registro, só leitura), para dizer
  de quem é cada pasta.
- O **conteúdo** de arquivos só em dois casos, quando você pede: procurar duplicados e conferir uma cópia.
  O conteúdo vira um resumo numérico (SHA-256) e é descartado. Arquivos que estão só na nuvem não são baixados.

## O que ele guarda, e onde
Na subpasta `data` da pasta do programa: as 2 últimas análises de cada unidade, o histórico de uso, suas
anotações, o histórico de operações, os ajustes e as regras baixadas. Esses arquivos contêm nomes das suas
pastas e não saem do computador. Para apagar tudo, apague a pasta `data` ou responda "Sim" na desinstalação.

## O que vai para a internet
- **Regras de identificação** (ligado por padrão, dá para desligar no cartão "Regras de identificação"): uma vez
  por dia, um pedido de leitura ao GitHub. Não leva identificador, nome de arquivo nem resultado de análise.
  Como em qualquer site, o GitHub vê o seu endereço IP e a versão do programa.
- **Versão nova do programa** (ligado por padrão, dá para desligar no cartão "Sobre"): o mesmo tipo de pedido, uma
  vez por dia. O instalador só é baixado quando você clica.
- **Instalação:** se o Windows não tiver o WebView2, o instalador baixa da Microsoft.
- A janela do programa usa o WebView2, um componente do Windows. Ele segue as configurações de diagnóstico do
  seu Windows, que este programa não controla.
- O programa não tem telemetria, anúncio, conta nem relatório automático de falha.

## Quando você compartilha algo
O relatório (HTML ou CSV) troca a pasta do seu perfil por `%USERPROFILE%`, mas mostra nomes de outras pastas,
jogos e programas. Confira antes de mandar para alguém ou anexar numa Issue, que é pública.
