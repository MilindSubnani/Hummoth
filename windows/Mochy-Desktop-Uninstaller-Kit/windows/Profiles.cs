using System;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;
using System.Collections.Generic;
using System.Globalization;
using System.Web.Script.Serialization;
using Map=System.Collections.Generic.Dictionary<string,object>;

static class Profiles {
#if TEST
    public static readonly string Root=Product.Root+"-Data";
#else
    public static readonly string Root=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),"Mochy");
#endif
    public static string Read(Stream stream){
        if(stream.Length>128*1024*1024)throw new InvalidDataException();
        using(var r=new StreamReader(stream,new UTF8Encoding(false,true),true,4096,true))return r.ReadToEnd();
    }
    static Map Json(Stream stream){
        var j=new JavaScriptSerializer{MaxJsonLength=134217728};
        return j.DeserializeObject(Read(stream)) as Map;
    }
    static object Get(object o,params string[] keys){
        foreach(var key in keys){
            var map=o as Map;
            if(map==null||!map.TryGetValue(key,out o))return null;
        }
        return o;
    }
    public static bool Exists(string path){
        Product.Validate(Path.GetDirectoryName(path));
        try{
            var attr=File.GetAttributes(path);
            if((attr&(FileAttributes.Directory|FileAttributes.ReparsePoint))!=0)throw new InvalidDataException();
            return true;
        }catch(FileNotFoundException){return false;}catch(DirectoryNotFoundException){return false;}
    }
    static string RegistryPath {get{return Path.Combine(Root,"profiles","registry.json");}}
    static string Folder(string id){
        if(id==null||!Regex.IsMatch(id,@"\A[a-zA-Z0-9-]{1,80}\z"))throw new InvalidDataException();
        return id=="primary"?Root:Path.Combine(Root,"profiles",id);
    }
    static HashSet<string> Ids(Map reg){
        var ids=new HashSet<string>(StringComparer.OrdinalIgnoreCase){"primary"};
        foreach(object p in (object[])reg["profiles"]){
            string id=(string)((Map)p)["id"];
            Folder(id);
            if(!ids.Add(id)&&id!="primary")throw new InvalidDataException();
        }
        if(!ids.Contains((string)reg["active"]))throw new InvalidDataException();
        return ids;
    }
    public static string Language(string dir){
        try{
            string id="primary";
            if(Exists(RegistryPath))using(var s=File.OpenRead(RegistryPath)){
                var reg=Json(s);Ids(reg);id=(string)reg["active"];
            }
            string file=Path.Combine(Folder(id),"Library.json");
            if(Exists(file))using(var s=File.OpenRead(file)){
                string language=Get(Json(s),"settings","prefs","behavior","language") as string;
                if(language=="system")return CultureInfo.CurrentUICulture.TwoLetterISOLanguageName;
                return language??"en";
            }
            string seed=Path.Combine(dir,"Mochy.locale");
            if(Exists(seed)&&new FileInfo(seed).Length<32)return File.ReadAllText(seed).Trim();
        }catch{}
        return "en";
    }
    static readonly Dictionary<string,string[]> Shapes=new Dictionary<string,string[]>{
        {"Library.json",new[]{"songs","playlists","events","settings"}},
        {"Link.json",new[]{"deviceId","devices","files"}},
        {"LocalIndex.json",new[]{"tracks"}},
        {"Cloud.json",new[]{"head","lists","taken","uploadCheckedAt"}},
        {"PendingListen.json",new[]{"song","startedAt","listenedMs"}}
    };
    // Remote thumbnail record: timestamp, SHA-256 of encoded image, image bytes.
    public static bool Cover(Stream stream){
        if(stream.Length<52||stream.Length>32*1024*1024)return false;
        var header=new byte[52];
        if(stream.Read(header,0,52)!=52)return false;
        string magic=BitConverter.ToString(header,40,12);
        if(!(magic.StartsWith("FF-D8-FF")||magic.StartsWith("89-50-4E-47-0D-0A-1A-0A")||
             magic.StartsWith("47-49-46-38")||(magic.StartsWith("52-49-46-46")&&magic.EndsWith("57-45-42-50"))))return false;
        stream.Position=40;
        using(var sha=System.Security.Cryptography.SHA256.Create())
            return BitConverter.ToString(sha.ComputeHash(stream))==BitConverter.ToString(header,8,32);
    }
    static void Cache(string dir,Func<string,Stream> reserve,Action check){
        string cache=Product.Validate(Path.Combine(dir,"remote-cover-cache-v1"));
        if(!Directory.Exists(cache))return;
        foreach(string file in Directory.EnumerateFiles(cache,"*.cover")){
            check();
            if(!Regex.IsMatch(Path.GetFileName(file),@"\A[a-f0-9]{64}\.cover\z")||!Exists(file))continue;
            using(var input=File.OpenRead(file))if(!Cover(input))continue;
            if(!Cover(reserve(file)))throw new InvalidDataException();
        }
    }
    public static void Plan(Func<string,Stream> reserve,Action check){
        var ids=new HashSet<string>{"primary"};
        if(Exists(RegistryPath))ids=Ids(Json(reserve(RegistryPath)));
        foreach(var id in ids){
            string dir=Folder(id);Cache(dir,reserve,check);
            foreach(var shape in Shapes){
                check();
                string path=Path.Combine(dir,shape.Key);
                if(!Exists(path))continue;
                var obj=Json(reserve(path));
                foreach(string key in shape.Value)if(!obj.ContainsKey(key))throw new InvalidDataException();
                if(shape.Key=="Library.json"&&!(Get(obj,"settings","prefs") is Map))throw new InvalidDataException();
                if(shape.Key=="LocalIndex.json"&&!(obj["tracks"] is object[])&&!(obj["tracks"] is Map))throw new InvalidDataException();
            }
        }
    }
}
