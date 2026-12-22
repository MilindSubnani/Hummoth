$words=@{
'en'=@('All profiles in this Windows account.','This permanently deletes preferences, playlists, history, cover cache, local indexes and pairing data for all Mochy profiles in this Windows account. Music and personal files are kept.','Close Mochy and try again. If files remain locked, restart Windows and retry.','A data file could not be verified. Run again with data removal unchecked.')
'es-419'=@('Todos los perfiles de esta cuenta de Windows.','Se eliminarán permanentemente las preferencias, listas, historial, caché de portadas, índices locales y vinculaciones de todos los perfiles de Mochy de esta cuenta de Windows. Se conservarán la música y los archivos personales.','Cierra Mochy y vuelve a intentarlo. Si el bloqueo persiste, reinicia Windows y reintenta la desinstalación.','No se pudo verificar un archivo de datos. Vuelve a iniciar el desinstalador sin marcar la eliminación de datos.')
'pt-BR'=@('Todos os perfis desta conta do Windows.','As preferências, playlists, histórico, cache de capas, índices locais e vínculos de todos os perfis do Mochy desta conta do Windows serão excluídos permanentemente. Músicas e arquivos pessoais serão mantidos.','Feche o Mochy e tente novamente. Se o bloqueio persistir, reinicie o Windows e tente de novo.','Não foi possível verificar um arquivo de dados. Execute novamente sem marcar a exclusão dos dados.')
'fr'=@('Tous les profils de ce compte Windows.','Les préférences, playlists, historiques, cache des pochettes, index locaux et associations de tous les profils Mochy de ce compte Windows seront définitivement supprimés. Votre musique et vos fichiers personnels seront conservés.','Fermez Mochy et réessayez. Si le blocage persiste, redémarrez Windows et réessayez.','Impossible de vérifier un fichier de données. Relancez la désinstallation sans cocher la suppression des données.')
'ko'=@('이 Windows 계정의 모든 프로필에 적용됩니다.','이 Windows 계정의 모든 Mochy 프로필에서 환경 설정, 재생목록, 기록, 표지 캐시, 로컬 색인 및 기기 연결 정보를 영구적으로 삭제합니다. 음악 및 개인 파일은 유지됩니다.','Mochy를 닫고 다시 시도하세요. 잠금이 계속되면 Windows를 다시 시작한 후 다시 시도하세요.','데이터 파일을 확인할 수 없습니다. 데이터 삭제를 선택하지 않고 다시 실행하세요.')
}
$all=[ordered]@{}
foreach($lang in $words.Keys){
 $file="$PSScriptRoot/../locales/$lang.json"
 $dict=Get-Content $file -Raw|ConvertFrom-Json -AsHashtable
 $dict.purgeDetail,$dict.confirmText,$dict.locked,$dict.unsafeData=$words[$lang]
 $all[$lang]=$dict
 $dict|ConvertTo-Json|Set-Content $file -Encoding utf8NoBOM
}
('export const MESSAGES=Object.freeze('+($all|ConvertTo-Json -Depth 6)+');')|Set-Content "$PSScriptRoot/../src/messages.mjs" -Encoding utf8NoBOM
