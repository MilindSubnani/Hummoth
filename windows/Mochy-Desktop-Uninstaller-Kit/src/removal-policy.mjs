/**
 * Pure removal-plan validator, for porting to the native host.
 * Input must come from a trusted installed-product manifest, NOT the renderer.
 * Returns selected relative file entries only. Does not access or delete any files.
 */
const kindScope = Object.freeze({
  executable:"install",packageFile:"install",shortcut:"shortcut",
  preference:"appData",libraryMetadata:"appData",cacheNonMedia:"appData"
});
const appDataKinds=new Set(["preference","libraryMetadata","cacheNonMedia"]);
export function validateRelativeFile(value) {
  if(typeof value!=="string"||!value||value.length>1024||value.includes("\\")||value.includes(":")||value.startsWith("/"))return false;
  return value.split("/").every(p=>p&&p!=="."&&p!==".."&&!/^[ .]|[ .]$/.test(p)&&!/[\x00-\x1f<>"|?*]/.test(p)&&!/^(CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])(?:\.|$)/i.test(p));
}
export function planRemoval(entries,{purgeAppData=false,confirmedPurge=false}={}){
  if(!Array.isArray(entries))throw new TypeError("MISSING_MANIFEST");
  if(purgeAppData!==true&&purgeAppData!==false)throw new TypeError("INVALID_PURGE_OPTION");
  if(purgeAppData&&!confirmedPurge)throw new TypeError("PURGE_NOT_CONFIRMED");
  const selected=[],preserved=[],seen=new Set();
  for(const e of entries){
    if(!e||e.containsUserMedia===true||e.owned!==true||e.type!=="file"||!Object.hasOwn(kindScope,e.kind)||e.scope!==kindScope[e.kind]){
      preserved.push(e);continue;
    }
    if(appDataKinds.has(e.kind)&&!purgeAppData){preserved.push(e);continue}
    if(!validateRelativeFile(e.relativeFile))throw new TypeError("UNSAFE_MANIFEST_PATH");
    // Reject duplicate or conflicting records rather than choosing one; Windows may be case insensitive.
    const key=e.scope+"/"+e.relativeFile.toLowerCase();
    if(seen.has(key))throw new TypeError("DUPLICATE_MANIFEST_ENTRY");seen.add(key);
    selected.push(Object.freeze({scope:e.scope,kind:e.kind,relativeFile:e.relativeFile}));
  }
  return Object.freeze({selected:Object.freeze(selected),preserved:Object.freeze(preserved)});
}
