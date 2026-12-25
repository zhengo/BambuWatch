# Invoked by build.ps1 package after a locked release build.
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$exe=Get-Item -LiteralPath 'target\release\bambuwatch.exe'
$version=$exe.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') {throw 'Missing EXE version'}
if (-not (Get-Content -LiteralPath packaging\使用说明.txt -Encoding UTF8 -First 1).Contains(" $version ")){throw 'Update the user guide version'}
$files=[ordered]@{
    'BambuWatch.exe'=$exe.FullName
    '使用说明.txt'='packaging\使用说明.txt'
    'LICENSE.txt'='LICENSE'
    '第三方声明.txt'='packaging\第三方声明.txt'
}
$dir=(New-Item -Path releases -ItemType Directory -Force).FullName
$name="BambuWatch-v$version-win-x64.zip"
$zip=Join-Path $dir $name
Add-Type -AssemblyName System.IO.Compression.FileSystem
$stream=[IO.File]::Open($zip,[IO.FileMode]::Create)
try {
    $archive=[IO.Compression.ZipArchive]::new($stream,[IO.Compression.ZipArchiveMode]::Create,$true,[Text.Encoding]::UTF8)
    try {
        foreach ($item in $files.GetEnumerator()){
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,(Resolve-Path -LiteralPath $item.Value).Path,$item.Key,[IO.Compression.CompressionLevel]::Optimal)
        }
    } finally { $archive.Dispose() }
} finally { $stream.Dispose() }
$check=[IO.Compression.ZipFile]::OpenRead($zip)
try {
    if($check.Entries.Count -ne $files.Count){ throw 'Unexpected file count' }
    foreach($entry in $check.Entries){
        if(-not $files.Contains($entry.FullName)){throw 'Unexpected file'}
        $inputStream=$entry.Open()
        try {
            $actual=(Get-FileHash -InputStream $inputStream -Algorithm SHA256).Hash
            if ($actual -ne (Get-FileHash -LiteralPath $files[$entry.FullName]).Hash){throw 'Archive validation failed'}
        } finally { $inputStream.Dispose() }
    }
} finally { $check.Dispose() }
$hash=(Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $name" | Set-Content -LiteralPath "$zip.sha256" -Encoding ASCII
Get-Item -LiteralPath $zip | Select-Object FullName,Length
Write-Output $hash
