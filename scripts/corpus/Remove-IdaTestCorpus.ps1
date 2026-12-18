<#
.SYNOPSIS
  Remove um corpus criado por New-IdaTestCorpus.ps1.
.DESCRIPTION
  -Path: desmonta e apaga o VHDX (só se o volume tiver o rótulo IDA-CORPUS).
  -Folder: apaga a pasta do modo pasta (só se ela tiver o expected.json desse modo).
#>
[CmdletBinding(SupportsShouldProcess, DefaultParameterSetName = 'Vhdx')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Vhdx')] [string] $Path,
    [Parameter(Mandatory, ParameterSetName = 'Folder')] [string] $Folder
)
$ErrorActionPreference = 'Stop'

if ($PSCmdlet.ParameterSetName -eq 'Folder') {
    $exp = Join-Path $Folder 'expected.json'
    if (-not (Test-Path $exp) -or (Get-Content $exp -Raw | ConvertFrom-Json).mode -ne 'pasta') {
        throw 'Esta pasta não é um corpus do IDA no modo pasta; nada foi feito.'
    }
    if ($PSCmdlet.ShouldProcess($Folder, 'Apagar a pasta do corpus')) {
        # A pasta "denied" não dá acesso ao usuário; como dono, ele pode devolvê-lo.
        $denied = Join-Path $Folder 'denied'
        if (Test-Path $denied) {
            icacls $denied /grant "*$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value):(OI)(CI)F" | Out-Null
        }
        # Remove primeiro os pontos de reanálise criados pelo corpus (só o link, nunca o
        # alvo): uma remoção recursiva não pode entrar no laço nem no link para C:\Windows.
        foreach ($rel in 'junction-loop\volta', 'symlink-out\windows') {
            $link = Join-Path $Folder $rel
            if (Test-Path -LiteralPath $link) {
                $item = Get-Item -LiteralPath $link -Force
                if (-not ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                    throw "$link deveria ser um link; nada foi apagado."
                }
                [IO.Directory]::Delete($item.FullName, $false)
            }
        }
        # Prefixo \\?\: o cenário "unicode" tem nomes terminados em ponto e em espaço,
        # que o Remove-Item não consegue apagar.
        [IO.Directory]::Delete('\\?\' + (Resolve-Path -LiteralPath $Folder).ProviderPath, $true)
    }
    return
}

if (-not $Path.EndsWith('.vhdx')) { throw 'Informe o arquivo .vhdx do corpus.' }
$img = Get-DiskImage -ImagePath $Path
if ($img.Attached) {
    $labels = $img | Get-Disk | Get-Partition | Get-Volume | ForEach-Object FileSystemLabel
    if ($labels -notcontains 'IDA-CORPUS') { throw 'Este VHDX não é um corpus do IDA; nada foi feito.' }
    Dismount-DiskImage -ImagePath $Path | Out-Null
}
if ($PSCmdlet.ShouldProcess($Path, 'Apagar o arquivo do disco virtual')) { Remove-Item $Path }
