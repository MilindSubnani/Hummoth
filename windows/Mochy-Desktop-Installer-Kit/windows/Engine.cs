using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Security.Cryptography;
using System.Reflection;
using System.Threading;
using Microsoft.Win32;

class Engine {
    public string Target,Operation;
    public volatile bool Cancel,Commit;
    public Action<string,int?,bool> Progress;
    public static string Hash(string path){
        using(var sha=SHA256.Create())using(var file=File.OpenRead(path))
            return BitConverter.ToString(sha.ComputeHash(file)).Replace("-","");
    }
    static Stream Resource(string name){return Assembly.GetExecutingAssembly().GetManifestResourceStream(name);}
    void Check(){if(Cancel)throw new OperationCanceledException();}
    public object Install(string input,string language,bool desktop){
        var undo=new Stack<Action>();
        string work=null;
        bool clean=true;
        try{
            Progress("prepare",null,true);
            if(Array.IndexOf(new[]{"en","fr","es-419","ko","pt-BR"},language)<0)throw new IOException("Locale");
            string dir=Product.Validate(input),old=Product.Location();
            bool update=old!=null;
            if(update&&!String.Equals(dir,old,StringComparison.OrdinalIgnoreCase))throw new IOException("Already installed elsewhere");
            if(!Directory.Exists(dir)){
                var missing=new Stack<string>();
                for(var p=new DirectoryInfo(dir);p!=null&&!p.Exists;p=p.Parent)missing.Push(p.FullName);
                while(missing.Count>0){
                    string part=missing.Pop();Directory.CreateDirectory(part);
                    undo.Push(()=>Directory.Delete(part));
                }
            }else if(!update&&Directory.GetFileSystemEntries(dir).Length!=0)throw new IOException("Use an empty folder");
            string app=Path.Combine(dir,"Mochy.exe"),seed=Path.Combine(dir,"Mochy.locale");
            if(update&&File.Exists(app))using(File.Open(app,FileMode.Open,FileAccess.ReadWrite,FileShare.None)){}
            Check();
            work=Path.Combine(dir,".mochy-"+Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(work);
            string stage=work;
            undo.Push(()=>{if(clean)Directory.Delete(stage,true);});
            string next=Path.Combine(work,"Mochy.exe");
            using(var zipped=new GZipStream(Resource("player"),CompressionMode.Decompress))
            using(var file=File.Create(next)){
                var buffer=new byte[262144];int n,last=-1;
                while((n=zipped.Read(buffer,0,buffer.Length))>0){
                    Check();file.Write(buffer,0,n);
#if TEST
                    if(Operation!=null)Thread.Sleep(5);
#endif
                    int pct=(int)(file.Position*85/Build.Length);
                    if(last!=pct){Progress("copy",pct,true);last=pct;}
                }
                file.Flush(true);
            }
            Check();
            if(Hash(next)!=Build.Hash)throw new InvalidDataException();
            Progress("configure",88,true);
            string locale=language=="es-419"?"es":language;
            if(update&&File.Exists(seed))locale=File.ReadAllText(seed).Trim();
            File.WriteAllText(Path.Combine(work,"Mochy.locale"),locale);
            using(var src=Resource("remove"))using(var dst=File.Create(Path.Combine(work,"Uninstall.exe")))src.CopyTo(dst);
            Check();
            Commit=true;
            Progress("finalize",94,false);
            foreach(string name in new[]{"Mochy.exe","Mochy.locale","Uninstall.exe"}){
                string dest=Path.Combine(dir,name),backup=Path.Combine(work,name+".old");
                if(File.Exists(dest)){
                    File.Move(dest,backup);undo.Push(()=>File.Move(backup,dest));
                }
                File.Move(Path.Combine(work,name),dest);undo.Push(()=>File.Delete(dest));
            }
            foreach(string link in new[]{Product.Menu,Product.Desktop}){
                bool create=link==Product.Menu||desktop;
                if(File.Exists(link)){
                    if(!create&&!update)continue;
                    try{Product.Shortcut(link,app,false);}catch{if(!create)continue;throw;}
                    byte[] saved=File.ReadAllBytes(link);
                    File.Delete(link);undo.Push(()=>File.WriteAllBytes(link,saved));
                }
                if(create){
                    undo.Push(()=>File.Delete(link));
                    Product.Shortcut(link,app,true); Product.Shortcut(link,app,false);
                }
            }
            if(!update)undo.Push(()=>Registry.CurrentUser.DeleteSubKey(Product.Key,false));
            using(var k=Registry.CurrentUser.CreateSubKey(Product.Key)){
                var values=new Dictionary<string,string>{
                    {"DisplayName","Mochy Desktop"},{"DisplayVersion","1.0.8"},{"DisplayIcon",app},
                    {"RemovalHash",Hash(Path.Combine(dir,"Uninstall.exe"))},{"LocaleHash",Hash(seed)},{"InstallLocation",dir},{"UninstallString","\""+Path.Combine(dir,"Uninstall.exe")+"\""}
                };
                foreach(var item in values){
                    string key=item.Key;object prior=k.GetValue(key);
                    if(update)undo.Push(()=>{using(var reg=Registry.CurrentUser.CreateSubKey(Product.Key)){
                        if(prior==null)reg.DeleteValue(key,false);else reg.SetValue(key,prior);
                    }});
                    k.SetValue(key,item.Value);
                }
            }
            if(Hash(app)!=Build.Hash||Product.Location()!=dir||File.ReadAllText(seed)!=locale)throw new IOException("Verification");
#if TEST
            if(Fail)throw new IOException("Test failure");
#endif
            Target=app;
            try{Directory.Delete(work,true);}catch(IOException){}catch(UnauthorizedAccessException){}
            return new {status="success",localeApplied=locale=="es"?"es-419":locale,existingPreferencePreserved=update};
        }catch(Exception e){
            System.Diagnostics.Trace.WriteLine(e);
            while(undo.Count>0){
                Action restore=undo.Pop();

                try{restore();}catch{clean=false;}
            }
            if(clean&&e is OperationCanceledException)return new {status="cancelled",rolledBack=true};
            return new {status="failed",code=clean?"installError":"rollbackFailed"};
        }
    }
#if TEST
    public bool Fail;
#endif
}
