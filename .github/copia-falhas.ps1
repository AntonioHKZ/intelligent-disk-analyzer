# Cópia verificada com o destino falhando no meio: disco cheio e disco removido.
# Só para o CI: cria um disco virtual, que o próprio teste desconecta.
$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "este roteiro é só para o CI" }
$vhd = "$env:RUNNER_TEMP\copia-falhas.vhdx"
@"
create vdisk file="$vhd" maximum=600 type=expandable
select vdisk file="$vhd"
attach vdisk
create partition primary
format fs=ntfs quick
assign letter=W
"@ | Set-Content "$env:RUNNER_TEMP\copia-falhas.txt" -Encoding ascii
diskpart /s "$env:RUNNER_TEMP\copia-falhas.txt"
if (-not (Test-Path "W:\")) { throw "o disco virtual não montou" }
$env:IDA_TESTE_VHD = $vhd
$env:IDA_TESTE_VHD_LETRA = "W"
cargo test -p ida-exec --test falhas -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { throw "a cópia não resistiu à falha do destino" }
