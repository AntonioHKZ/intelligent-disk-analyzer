# Validações em volumes de verdade que o desenvolvedor não tem: ReFS (executor)
# e NTFS com a MFT fragmentada (leitura). Só para o CI: cria discos virtuais.
$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "este roteiro é só para o CI" }

function Disco($letra, $fs, $mb) {
  $vhd = "$env:RUNNER_TEMP\volumes-$fs.vhdx"
  @"
create vdisk file="$vhd" maximum=$mb type=expandable
select vdisk file="$vhd"
attach vdisk
create partition primary
"@ | Set-Content "$env:RUNNER_TEMP\volumes.txt" -Encoding ascii
  diskpart /s "$env:RUNNER_TEMP\volumes.txt" | Out-Null
  $p = Get-DiskImage -ImagePath $vhd | Get-Disk | Get-Partition | Where-Object Type -ne 'Reserved' | Select-Object -First 1
  $p | Format-Volume -FileSystem $fs -Confirm:$false | Out-Null
  $p | Set-Partition -NewDriveLetter $letra
  if ((Get-Volume -DriveLetter $letra).FileSystem -ne $fs) { throw "o disco $fs não montou" }
}

Disco "R" "ReFS" 51200
$env:IDA_TESTE_REFS_LETRA = "R"
cargo test -p ida-exec --test refs -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { throw "o executor falhou no ReFS" }

Disco "M" "NTFS" 300
$env:IDA_TESTE_MFT_LETRA = "M"
cargo test --release -p ida-scan --test mft_fragmentada -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { throw "a MFT fragmentada foi lida errado" }
