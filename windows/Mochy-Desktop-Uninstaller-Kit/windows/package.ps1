$source=$PSScriptRoot
$kitRoot=Split-Path $source
$stage=(New-Item -ItemType Directory "$PWD/remove-$([guid]::NewGuid())").FullName
$view=(New-Item -ItemType Directory "$stage/web").FullName
Copy-Item "$out/*.dll","$out/*.txt" $stage
Copy-Item "$kitRoot/assets","$kitRoot/src" $view -Recurse
Copy-Item "$source\bridge.js" $view
(Get-Content "$kitRoot/index.html" -Raw).Replace('<head>','<head><meta http-equiv="Content-Security-Policy" content="default-src ''self''; object-src ''none''; base-uri ''none''; connect-src ''none''; frame-src ''none''; style-src ''self'' ''unsafe-inline''"><script src="bridge.js"></script>')|Set-Content "$view/index.html" -Encoding utf8NoBOM
(Get-Content "$kitRoot/styles.css" -Raw)+(Get-Content native.css -Raw)+'
.meta[hidden]{display:none}
body:not(.ready){visibility:hidden}
.visual video{transition:opacity .18s ease!important}
'|Set-Content "$view/styles.css" -Encoding utf8NoBOM
$removeFlags=$flags+@('/define:REMOVE','/r:System.Web.Extensions.dll')
$sources=@('Product.cs','Build.cs',"$source\Removal.cs","$source\Profiles.cs")

& $csc "/out:$stage/Host.exe" @removeFlags "/r:$lib/Microsoft.Web.WebView2.Core.dll" "/r:$lib/Microsoft.Web.WebView2.WinForms.dll" @sources Host.cs "$source\Bridge.cs" "$source\Smoke.cs"
if($LASTEXITCODE){throw 'Removal host'}
$packed="$stage.zip"
[IO.Compression.ZipFile]::CreateFromDirectory($stage,$packed)
& $csc @flags /define:REMOVE /out:Remove.exe "/resource:$packed,package" Bootstrap.cs Product.cs Build.cs
if($LASTEXITCODE){throw 'Removal launcher'}
if($Test){
 & $csc "/out:$out/RemovalTests.exe" @removeFlags /target:exe /resource:player.gz,player /resource:Remove.exe,remove @sources Engine.cs "$source\RemovalTests.cs"
 if($LASTEXITCODE){throw 'Removal tests'}
}
