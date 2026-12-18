# Confere o instalador de verdade (ADR 0004 e 0017). Só para o CI: instala,
# cria um disco virtual e desinstala.
$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "este roteiro é só para o CI" }
$inst = (Get-ChildItem target\release\bundle\nsis\*.exe | Select-Object -First 1).FullName
$nome = "Intelligent Disk Analyzer"

function Instalar([string[]]$argumentos) {
  $p = Start-Process $inst -ArgumentList $argumentos -PassThru
  if (-not $p.WaitForExit(300000)) { $p.Kill(); throw "o instalador travou: $argumentos" }
  if ($p.ExitCode -ne 0) { throw "o instalador saiu com $($p.ExitCode): $argumentos" }
}

# A mesma conferência que o app faz antes do UAC (ida_broker::trust).
function Conferir($pasta, [switch]$recusa) {
  $env:IDA_BROKER_INSTALADO = "$pasta\ida-broker.exe"
  if ($recusa) { $env:IDA_BROKER_RECUSA = "1" } else { Remove-Item Env:IDA_BROKER_RECUSA -ErrorAction Ignore }
  cargo test -q -p ida-broker --lib installed_broker_is_trusted -- --ignored
  if ($LASTEXITCODE -ne 0) { icacls $pasta; icacls (Split-Path $pasta -Qualifier | Join-Path -ChildPath "\"); throw "conferência do auxiliar em $pasta" }
}

function Completa($pasta) {
  foreach ($f in "ida-app.exe", "ida-broker.exe", "data", "LICENCAS-TERCEIROS.txt") {
    if (-not (Test-Path "$pasta\$f")) { throw "faltou $f em $pasta" }
  }
}

# Compila o teste antes, para o tempo dele não se misturar com o do instalador.
cargo test -q -p ida-broker --lib --no-run

# 1. Pasta sugerida: unidade fixa NTFS que não é a do Windows.
$outra = Get-CimInstance Win32_LogicalDisk -Filter "DriveType=3" |
  Where-Object { $_.FileSystem -eq "NTFS" -and $_.DeviceID -ne $env:SystemDrive } | Sort-Object DeviceID | Select-Object -First 1
$esperada = if ($outra) { "$($outra.DeviceID)\$nome" } else { "$env:ProgramFiles\$nome" }
Instalar "/P"
Completa $esperada
Write-Host "1. pasta padrão: $esperada"
icacls "$(Split-Path $esperada -Qualifier)\"

# 2. Permissões: ninguém além de administradores altera o programa.
$acl = Get-Acl $esperada
if (-not $acl.AreAccessRulesProtected) { throw "a pasta do programa ainda herda permissões" }
$escrita = 0x2 -bor 0x4 -bor 0x10 -bor 0x40 -bor 0x100 -bor 0x10000 -bor 0x40000 -bor 0x80000
$ruins = $acl.Access | Where-Object {
  $sid = try { $_.IdentityReference.Translate([System.Security.Principal.SecurityIdentifier]).Value } catch { "" }
  ($sid -notin "S-1-5-18", "S-1-5-32-544") -and $_.AccessControlType -eq "Allow" -and (([int]$_.FileSystemRights) -band $escrita)
}
if ($ruins) { $ruins | Format-List; throw "a pasta do programa ficou gravável" }

# Atualização (a linha de comando de ida_exec::start_installer, sem o /R): fica na
# mesma pasta, com os dados, mesmo havendo outra unidade para sugerir.
function Atualizar($pasta) {
  Set-Content "$pasta\data\marca.txt" "meu"
  $acl = (Get-Acl $pasta).Sddl, (Get-Acl "$pasta\data").Sddl
  Remove-Item "$pasta\LICENCAS-TERCEIROS.txt"
  Instalar "/P", "/UPDATE"
  Completa $pasta
  if (-not (Test-Path "$pasta\data\marca.txt")) { throw "a atualização apagou os dados" }
  if (Compare-Object $acl ((Get-Acl $pasta).Sddl, (Get-Acl "$pasta\data").Sddl)) { throw "a atualização mudou as permissões" }
}
Atualizar $esperada
$pf = "$env:ProgramFiles\$nome"
if ($esperada -ne $pf) {
  Instalar "/S", "/D=$pf"
  Atualizar $pf
}
Write-Host "1b. atualizar fica na mesma pasta e mantém os dados"

# A raiz do D: dos runners pertence a uma conta de serviço (o auxiliar recusa,
# com razão): a conferência completa usa um volume NTFS recém-formatado, como o
# de uma unidade de dados comum.
function Disco($letra, $fs) {
  $vhd = "$env:RUNNER_TEMP\$fs.vhdx"
  @"
create vdisk file="$vhd" maximum=1024 type=expandable
select vdisk file="$vhd"
attach vdisk
create partition primary
format fs=$fs quick
assign letter=$letra
"@ | Set-Content "$env:RUNNER_TEMP\dp.txt" -Encoding ascii
  diskpart /s "$env:RUNNER_TEMP\dp.txt" | Out-Null
  if (-not (Test-Path "${letra}:\")) { throw "o disco $fs não montou" }
}
Disco "V" "ntfs"
icacls "V:\"
Instalar "/S", "/D=V:\$nome"
Completa "V:\$nome"
Conferir "V:\$nome"
Write-Host "2. permissões do ADR 0004, e o auxiliar confia na instalação"

# 3. Pasta de outra coisa: o programa vai para uma subpasta e não tranca a dela.
New-Item -ItemType Directory C:\IDA-ocupada | Out-Null
Set-Content C:\IDA-ocupada\importante.txt "meu"
$antes = (Get-Acl C:\IDA-ocupada).Sddl
Instalar "/S", "/D=C:\IDA-ocupada"
Completa "C:\IDA-ocupada\$nome"
if ((Get-Acl C:\IDA-ocupada).Sddl -ne $antes) { throw "mexeu nas permissões de uma pasta que não é dele" }
Write-Host "3. pasta ocupada fica como estava"

# 4. data\ plantada como junção: as permissões do alvo não podem mudar.
New-Item -ItemType Directory C:\IDA-alvo, C:\IDA-plantada | Out-Null
Set-Content C:\IDA-alvo\segredo.txt "x"
New-Item -ItemType Junction C:\IDA-plantada\data -Target C:\IDA-alvo | Out-Null
$antes = (Get-Acl C:\IDA-alvo).Sddl, (Get-Acl C:\IDA-alvo\segredo.txt).Sddl
Instalar "/S", "/D=C:\IDA-plantada"
$depois = (Get-Acl C:\IDA-alvo).Sddl, (Get-Acl C:\IDA-alvo\segredo.txt).Sddl
if (Compare-Object $antes $depois) { throw "o instalador abriu as permissões do alvo da junção" }
Write-Host "4. junção plantada não abre o alvo"

# 5. DLL plantada ao lado do auxiliar, gravável por todos: recusado.
Instalar "/S", "/D=C:\IDA-dll"
Conferir "C:\IDA-dll"
Set-Content C:\IDA-dll\bcrypt.dll "x"
icacls C:\IDA-dll\bcrypt.dll /grant "*S-1-1-0:F" | Out-Null
Conferir "C:\IDA-dll" -recusa
Write-Host "5. DLL plantada desliga a elevação"

# 6. exFAT não tem permissões: instala, mas o auxiliar é recusado.
Disco "X" "exfat"
Instalar "/S", "/D=X:\IDA"
Completa "X:\IDA"
Conferir "X:\IDA" -recusa
Write-Host "6. exFAT: instala, sem recursos de administrador"

# 7. Desinstalar em silêncio: o programa sai, os dados e o alvo da junção ficam.
Set-Content C:\IDA-dll\data\historico.txt "meu"
foreach ($d in "C:\IDA-dll", "C:\IDA-plantada") {
  $p = Start-Process "$d\uninstall.exe" -ArgumentList "/S", "_?=$d" -PassThru
  if (-not $p.WaitForExit(120000)) { $p.Kill(); throw "a desinstalação travou" }
  if (Test-Path "$d\ida-app.exe") { throw "o programa continua em $d" }
}
if (-not (Test-Path C:\IDA-dll\data\historico.txt)) { throw "a desinstalação apagou os dados sem perguntar" }
if (-not (Test-Path C:\IDA-alvo\segredo.txt)) { throw "a desinstalação entrou na junção" }
Write-Host "7. desinstalar mantém os dados"
