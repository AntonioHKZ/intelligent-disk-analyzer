# Publicar uma versão do programa

O anúncio da versão é assinado com Ed25519, com uma chave **separada** da das regras (ADR 0017), e publicado na
Release `app`, ao lado do instalador. A chave privada fica fora do repositório e não vai para o CI. Guarde uma
cópia de segurança: sem ela, os programas já instalados não aceitam mais nenhuma versão.

1. Aumente a versão em `Cargo.toml` (`a.b.c` ou `a.b.c-beta.n`) e envie.
2. Gere o instalador no CI e baixe o artefato:
   ```powershell
   gh workflow run ci.yml -f so_instalador=true
   ```
3. Escreva as novidades em texto puro (`notas.txt`, até 4 000 caracteres) e assine:
   ```powershell
   $f = Get-Item .\IDA-instalador.exe
   ```
   ```powershell
   cargo run -q -p ida-rules --bin ida-regras -- app-assinar D:\dev\chaves\ida-app.chave 0.1.0-beta.2 $f.Length (Get-FileHash $f).Hash.ToLower() notas.txt | Out-File -Encoding utf8 atualizacao.json
   ```
   A ferramenta diz com que nome subir o instalador (`IDA-<versão>-instalador.exe`).
4. Confira o anúncio com a chave embutida no programa: o tamanho e o SHA-256 mostrados precisam ser os do
   instalador.
   ```powershell
   cargo run -q -p ida-rules --bin ida-regras -- app-conferir atualizacao.json
   ```
5. Suba primeiro o instalador e só depois o anúncio:
   ```powershell
   gh release upload app IDA-<versão>-instalador.exe
   ```
   ```powershell
   gh release upload app atualizacao.json --clobber
   ```

Com a assinatura de código, o instalador é assinado **antes** do passo 3: o anúncio traz o resumo do arquivo
final. 
