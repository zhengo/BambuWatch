# Invoked by build.ps1 package after a locked release build.
param([switch]$Local)
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$exe=if($Local){Get-Item -LiteralPath 'target\standard\release\bambuwatch.exe'}else{Get-Item -LiteralPath 'target\release\bambuwatch.exe'}
$version=$exe.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') {throw 'Missing EXE version'}
if (-not (Get-Content -LiteralPath packaging\使用说明.txt -Encoding UTF8 -First 1).Contains(" $version ")){throw 'Update the user guide version'}
$guideLines=Get-Content -LiteralPath packaging\使用说明.txt -Encoding UTF8
$duplicates=$guideLines | Where-Object { $_.Length -ge 32 } | Group-Object | Where-Object { $_.Count -gt 1 }
if($duplicates){throw 'Duplicate user guide paragraph'}
foreach($line in $guideLines){
    if(([regex]::Matches($line,'「')).Count -ne ([regex]::Matches($line,'」')).Count){throw 'Broken quotation in user guide'}
}
$files=[ordered]@{
    'BambuWatch.exe'=$exe.FullName
    '使用说明.txt'='packaging\使用说明.txt'
    'LICENSE.txt'='LICENSE'
    '第三方声明.txt'='packaging\第三方声明.txt'
}
$root=if($Local){'packages'}else{'releases'}
$dir=(New-Item -Path $root -ItemType Directory -Force).FullName
$stem="BambuWatch-v$version-win-x64"
if ($Local){
    $out=(New-Item -Path (Join-Path $dir $stem) -ItemType Directory -Force).FullName
    foreach($item in $files.GetEnumerator()){
        $dest=Join-Path $out $item.Key
        if((Test-Path -LiteralPath $dest) -and (Get-FileHash -LiteralPath $dest).Hash -eq (Get-FileHash -LiteralPath $item.Value).Hash){continue}
        Copy-Item -LiteralPath $item.Value -Destination $dest -Force
    }
}
$name="$stem.zip"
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
