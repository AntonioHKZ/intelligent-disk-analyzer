<#
.SYNOPSIS
  Cria o corpus de testes do Intelligent Disk Analyzer.
.DESCRIPTION
  Modo padrão (-Path): cria um disco virtual (VHDX), formata e preenche os cenários.
  O script recusa escrever em qualquer volume cujo rótulo não seja IDA-CORPUS.
  Requer PowerShell como administrador.

  Modo pasta (-Folder): preenche uma pasta nova num volume existente, sem VHDX e sem
  administrador. Serve para validar os testes do corpus no computador de quem
  desenvolve; cenários que exigem privilégio (link simbólico, esparso) são pulados
  quando não puderem ser criados, e saem do expected.json.

  Em ambos os modos, o caminho do corpus é a última linha da saída, e o arquivo
  expected.json na raiz do corpus guarda os valores conhecidos por construção.
.EXAMPLE
  .\New-IdaTestCorpus.ps1 -Path D:\ida-corpus\ntfs.vhdx -FileSystem NTFS
.EXAMPLE
  .\New-IdaTestCorpus.ps1 -Folder $env:TEMP\ida-corpus
#>
[CmdletBinding(DefaultParameterSetName = 'Vhdx')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Vhdx')] [string] $Path,
    [Parameter(ParameterSetName = 'Vhdx')] [ValidateSet('NTFS', 'exFAT', 'ReFS')] [string] $FileSystem = 'NTFS',
    [Parameter(ParameterSetName = 'Vhdx')] [int] $SizeGB = 8,
    [Parameter(Mandatory, ParameterSetName = 'Folder')] [string] $Folder
)
$ErrorActionPreference = 'Stop'
$Label = 'IDA-CORPUS'
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')

if ($PSCmdlet.ParameterSetName -eq 'Folder') {
    if (Test-Path $Folder) { throw "Já existe $Folder. Informe uma pasta nova." }
    $root = (New-Item -ItemType Directory -Path $Folder).FullName
    $FileSystem = (Get-Volume -FilePath $root).FileSystem
    $mode = 'pasta'
} else {
    if (-not $isAdmin) {
        throw 'Execute o PowerShell como administrador (necessário para criar e montar o VHDX).'
    }
    # Dev Drive (ReFS) exige pelo menos 50 GB; o VHDX é expansível, então não ocupa isso de fato.
    if ($FileSystem -eq 'ReFS' -and $SizeGB -lt 50) { $SizeGB = 50 }
    if (Test-Path $Path) { throw "Já existe um arquivo em $Path. Remova-o com Remove-IdaTestCorpus.ps1." }
    New-Item -ItemType Directory -Force -Path (Split-Path $Path) | Out-Null

    # diskpart funciona em todas as edições do Windows (New-VHD exige Hyper-V).
    $dp = @"
create vdisk file="$Path" maximum=$($SizeGB * 1024) type=expandable
select vdisk file="$Path"
attach vdisk
create partition primary
"@
    $tmp = New-TemporaryFile
    Set-Content -Path $tmp -Value $dp -Encoding ascii
    diskpart /s $tmp | Out-Null
    Remove-Item $tmp

    $disk = Get-DiskImage -ImagePath $Path | Get-Disk
    $part = $disk | Get-Partition | Where-Object Type -ne 'Reserved' | Select-Object -First 1
    if ($FileSystem -eq 'ReFS') {
        try { $vol = $part | Format-Volume -DevDrive -NewFileSystemLabel $Label -Confirm:$false }
        catch { $vol = $part | Format-Volume -FileSystem ReFS -NewFileSystemLabel $Label -Confirm:$false } # Windows Server
    } else {
        $vol = $part | Format-Volume -FileSystem $FileSystem -NewFileSystemLabel $Label -Confirm:$false
    }
    $part | Add-PartitionAccessPath -AssignDriveLetter
    $letter = (Get-Partition -DiskNumber $disk.Number -PartitionNumber $part.PartitionNumber).DriveLetter
    $root = "${letter}:\"

    # Trava de segurança: só escreve num volume com o rótulo do corpus.
    if ((Get-Volume -DriveLetter $letter).FileSystemLabel -ne $Label) { throw "Rótulo inesperado em $root; abortando." }
    $mode = 'vhdx'
}

$expected = [ordered]@{ filesystem = $FileSystem; mode = $mode; admin = $isAdmin; scenarios = [ordered]@{} }
function Write-Bytes([string]$file, [long]$size) {
    $fs = [IO.File]::Open($file, 'CreateNew')
    try {
        $buf = New-Object byte[] ([Math]::Min($size, 1MB))
        (New-Object Random 42).NextBytes($buf)
        $left = $size
        while ($left -gt 0) { $n = [Math]::Min($left, $buf.Length); $fs.Write($buf, 0, $n); $left -= $n }
    } finally { $fs.Dispose() }
}
function Scenario([string]$name) { $p = Join-Path $root $name; New-Item -ItemType Directory -Force $p | Out-Null; $p }
$ntfs = $FileSystem -ne 'exFAT'

# many-small e tiny-resident
$p = Scenario 'many-small'
$kb = New-Object byte[] 1024
for ($i = 1; $i -le 50000; $i++) { [IO.File]::WriteAllBytes("$p\f$($i.ToString('D5')).bin", $kb) }
$expected.scenarios['many-small'] = @{ files = 50000; logical = 50000 * 1024 }
$p = Scenario 'tiny-resident'
$b100 = New-Object byte[] 100
for ($i = 1; $i -le 1000; $i++) { [IO.File]::WriteAllBytes("$p\t$($i.ToString('D4')).txt", $b100) }
$expected.scenarios['tiny-resident'] = @{ files = 1000; logical = 100000 }

# unicode e caminhos longos
$p = Scenario 'unicode'
foreach ($n in @('Relatório de ação.txt', 'jogo 🎮.sav', 'naïve – ñ.bin')) { Write-Bytes (Join-Path $p $n) 4096 }
Write-Bytes ("\\?\" + (Join-Path $p 'termina com ponto.')) 4096
Write-Bytes ("\\?\" + (Join-Path $p 'termina com espaço ')) 4096
$expected.scenarios['unicode'] = @{ files = 5; logical = 5 * 4096 }
$p = Scenario 'long-paths'
$deep = $p
1..12 | ForEach-Object { $deep = Join-Path $deep ('pasta-com-nome-bem-comprido-{0:D2}' -f $_) }
[IO.Directory]::CreateDirectory("\\?\$deep") | Out-Null
Write-Bytes "\\?\$deep\no-fundo.bin" 12345
$expected.scenarios['long-paths'] = @{ files = 1; logical = 12345 }

# jogos sintéticos (identificação na Fase 3)
$g = Scenario 'games'
$lib = Join-Path $g 'SteamLibrary\steamapps'
New-Item -ItemType Directory -Force "$lib\common\Jogo Exemplo" | Out-Null
Write-Bytes "$lib\common\Jogo Exemplo\data.pak" 5MB
Set-Content "$lib\appmanifest_999999.acf" -Encoding utf8 -Value @'
"AppState"
{
	"appid"		"999999"
	"name"		"Jogo Exemplo"
	"installdir"		"Jogo Exemplo"
	"SizeOnDisk"		"5242880"
	"StateFlags"		"4"
}
'@
New-Item -ItemType Directory -Force "$g\Unity Game\Unity Game_Data" | Out-Null
Write-Bytes "$g\Unity Game\UnityPlayer.dll" 30000
Write-Bytes "$g\Unity Game\Unity Game.exe" 650000
Write-Bytes "$g\Unity Game\Unity Game_Data\sharedassets0.assets" 2MB
New-Item -ItemType Directory -Force "$g\Unreal Game\Engine\Binaries\Win64", "$g\Unreal Game\UnrealGame\Content\Paks" | Out-Null
Write-Bytes "$g\Unreal Game\UnrealGame\Content\Paks\UnrealGame-Windows.pak" 3MB
New-Item -ItemType Directory -Force "$g\Epic Orphan\Saved\SaveGames" | Out-Null
Write-Bytes "$g\Epic Orphan\Saved\SaveGames\slot1.sav" 200000
Write-Bytes "$g\Epic Orphan\Content.pak" 4MB

if ($ntfs) {
    # hard links: 1 arquivo, 3 nomes
    $p = Scenario 'hardlinks'
    Write-Bytes "$p\original.bin" 8MB
    New-Item -ItemType HardLink -Path "$p\link1.bin" -Target "$p\original.bin" | Out-Null
    New-Item -ItemType HardLink -Path "$p\link2.bin" -Target "$p\original.bin" | Out-Null
    $expected.scenarios['hardlinks'] = @{ files = 1; logical = 8MB; hardlink_dups = 2 }

    # junção em laço e link simbólico para fora
    $p = Scenario 'junction-loop'
    New-Item -ItemType Junction -Path "$p\volta" -Target $p | Out-Null
    $expected.scenarios['junction-loop'] = @{ follow = $false }
    $p = Scenario 'symlink-out'
    try {
        New-Item -ItemType SymbolicLink -Path "$p\windows" -Target $env:SystemRoot | Out-Null
        $expected.scenarios['symlink-out'] = @{ follow = $false }
    } catch {
        Write-Warning "Link simbólico exige administrador ou Modo de Desenvolvedor; cenário pulado."
    }

    # ADS
    $p = Scenario 'ads'
    Write-Bytes "$p\com-ads.txt" 1000
    # 64 KiB: o ReFS limita fluxos alternativos a 128 KiB.
    $ads = New-Object byte[] 64KB
    if ($PSVersionTable.PSVersion.Major -ge 6) {
        Set-Content -Path "$p\com-ads.txt" -Stream 'extra' -Value $ads -AsByteStream
    } else {
        Set-Content -Path "$p\com-ads.txt" -Stream 'extra' -Value $ads -Encoding Byte
    }
    $expected.scenarios['ads'] = @{ files = 1; logical = 1000; ads_bytes = 64KB }
}
if ($FileSystem -eq 'NTFS') {
    # esparso: 1 GiB lógico, 1 MiB escrito
    $p = Scenario 'sparse'
    $f = "$p\esparso.bin"
    Write-Bytes $f 1MB
    fsutil sparse setflag $f | Out-Null
    $okSparse = $LASTEXITCODE -eq 0
    if ($okSparse) { fsutil file seteof $f 1073741824 | Out-Null; $okSparse = $LASTEXITCODE -eq 0 }
    if ($okSparse) {
        $expected.scenarios['sparse'] = @{ logical = 1GB; allocated_max = 2MB }
    } else {
        Write-Warning "fsutil recusou o arquivo esparso (exige administrador?); cenário pulado."
    }

    # compressão NTFS
    $p = Scenario 'compressed'
    compact /c /q $p | Out-Null
    $txt = ('Intelligent Disk Analyzer ' * 40000)
    1..20 | ForEach-Object { Set-Content "$p\texto$_.txt" -Value $txt -Encoding ascii }
    $expected.scenarios['compressed'] = @{ allocated_less_than_logical = $true }

    # pasta sem permissão para o usuário atual (o administrador mantém acesso via SYSTEM/Administradores)
    $p = Scenario 'denied'
    Write-Bytes "$p\segredo.bin" 4096
    # SIDs em vez de nomes: funcionam em Windows de qualquer idioma.
    icacls $p /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "icacls falhou em $p" }
    $expected.scenarios['denied'] = @{ flagged_when_not_admin = $true }
}

$expected | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $root 'expected.json') -Encoding utf8
Write-Host "Corpus pronto em $root ($FileSystem). Rode: ida-bench $root --backend all"
$root
