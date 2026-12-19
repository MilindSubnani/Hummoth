param([Parameter(Mandatory)][string]$Installer,[string]$ExpectedPlayer)
$ErrorActionPreference='Stop'
function Test-MochyFile([byte[]]$b,$name){
 $opt=[BitConverter]::ToInt32($b,60)+24
 if([BitConverter]::ToUInt16($b,$opt) -ne 523){throw "Expected PE32+ $name"}
 if([BitConverter]::ToUInt64($b,$opt+144) -ne 0){throw "Unexpected certificate table in $name"}
 $file=[IO.Path]::Combine([IO.Path]::GetTempPath(),"MochyCheck-$([guid]::NewGuid()).exe")
 try{
   [IO.File]::WriteAllBytes($file,$b)
   $status=(Get-AuthenticodeSignature -LiteralPath $file).Status
   if($status -ne 'NotSigned'){throw "$name $status"}
   "$name $status SHA256 $(Digest $b)"
 }finally{[IO.File]::Delete($file)}
}
function Read-Bytes($stream){
 $ms=[IO.MemoryStream]::new()
 try{$stream.CopyTo($ms);return ,$ms.ToArray()}finally{$stream.Dispose();$ms.Dispose()}
}
function Read-Resource([byte[]]$bytes,$name){
 $asm=[Reflection.Assembly]::Load($bytes)
 return ,(Read-Bytes $asm.GetManifestResourceStream($name))
}
function Read-Entry([byte[]]$bytes,$name){
 $z=[IO.Compression.ZipArchive]::new([IO.MemoryStream]::new($bytes))
 try{
 $item=$z.Entries|Where-Object {$_.FullName.Replace('\','/') -eq $name}
 return ,(Read-Bytes $item.Open())
 }finally{$z.Dispose()}
}
function Digest([byte[]]$bytes){[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))}

$raw=[IO.File]::ReadAllBytes((Resolve-Path $Installer).Path)
Test-MochyFile $raw 'Installer R8'
$hostBytes=Read-Entry (Read-Resource $raw package) 'Host.exe'
Test-MochyFile $hostBytes 'Setup/Host.exe'
$gz=Read-Resource $hostBytes player
$playerBytes=Read-Bytes ([IO.Compression.GzipStream]::new([IO.MemoryStream]::new($gz),[IO.Compression.CompressionMode]::Decompress))
Test-MochyFile $playerBytes 'Mochy.exe'
if($ExpectedPlayer -and (Digest $playerBytes) -ne $ExpectedPlayer){throw 'Unexpected player'}
$removeBytes=Read-Resource $hostBytes remove
Test-MochyFile $removeBytes 'Uninstall.exe'
$inner=Read-Entry (Read-Resource $removeBytes package) 'Host.exe'
Test-MochyFile $inner 'Removal/Host.exe'
