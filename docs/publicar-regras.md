# Publicar um pacote de regras

Os pacotes de regras são assinados com Ed25519 (ADR 0005) e publicados na Release `regras` do repositório.
A ferramenta `ida-regras` só escreve na saída padrão; quem grava os arquivos é o shell.

## Uma vez: a chave
A chave privada **nunca** entra no repositório (`*.chave` está no `.gitignore`) e não vai para o CI.
Guarde uma cópia de segurança: sem ela, não há como publicar uma versão que os apps já instalados aceitem.

```powershell
cargo run -q -p ida-rules --bin ida-regras -- chave | Out-File -Encoding ascii D:\dev\chaves\ida-regras.chave
cargo run -q -p ida-rules --bin ida-regras -- publica D:\dev\chaves\ida-regras.chave
```

A chave pública impressa vai em `crates/ida-rules/src/sign.rs` (`PUBLIC_KEY`). Trocar a chave exige uma versão
nova do app.

## A cada publicação
1. Edite o pacote (pode partir de `crates/ida-rules/regras/embutidas.toml`) e **aumente `versao`**. O app
   ignora versões iguais ou menores que as que já conhece, inclusive a embutida.
2. Rode os testes (`cargo test --workspace`). O pacote passa pelas mesmas validações do embutido: nada de
   `pode-mover`, nomes e caminhos simples, limites de tamanho.
3. Assine e gere o manifesto:
   ```powershell
   cargo run -q -p ida-rules --bin ida-regras -- assinar D:\dev\chaves\ida-regras.chave regras.toml | Out-File -Encoding ascii manifesto.json
   ```
   A ferramenta recusa uma chave diferente de `PUBLIC_KEY` e diz com que nome subir o pacote
   (`regras-<versao>.toml`).
4. Confira com a chave embutida no app:
   ```powershell
   cargo run -q -p ida-rules --bin ida-regras -- conferir manifesto.json regras-<versao>.toml
   ```
5. Suba os dois arquivos na Release `regras` (substituindo o `manifesto.json` anterior; os pacotes antigos
   podem ficar):
   ```powershell
   gh release upload regras regras-<versao>.toml manifesto.json --clobber
   ```

O pacote precisa ser enviado com os mesmos bytes que foram assinados: não edite depois de assinar. 
