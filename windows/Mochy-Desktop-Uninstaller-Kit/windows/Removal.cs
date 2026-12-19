using System;
using System.IO;
using System.Diagnostics;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;

sealed class Removal {
    public Action<string,int?,bool> Progress;
    public volatile bool Commit,Cancel;
    public string Operation;
    public readonly string Dir=Product.Validate(Product.Location());
    public readonly string Language;
    public Removal(){Language=Profiles.Language(Dir);}
    string App {get{return Path.Combine(Dir,"Mochy.exe");}}
    string Self {get{return Path.Combine(Dir,"Uninstall.exe");}}
    public bool Running(){
        try{
            string path=Path.Combine(Profiles.Root,"instance.lock");
            if(Profiles.Exists(path))using(File.Open(path,FileMode.Open,FileAccess.Read,FileShare.None)){}
        }catch(IOException ex){if((ex.HResult&65535)==32)return true;}catch(UnauthorizedAccessException){}
#if !TEST
        foreach(var p in Process.GetProcessesByName("Mochy")){
            using(p){try{if(!p.HasExited)return true;}catch{return true;}}
        }
#endif
        return false;
    }
    public bool Registered(){
        using(var k=Registry.CurrentUser.OpenSubKey(Product.Key))
            return k!=null&&Product.Location()==Dir&&(string)k.GetValue("UninstallString")=="\""+Self+"\""&&
                (string)k.GetValue("DisplayIcon")==App&&Profiles.Exists(Self);
    }
    public bool CanPurge(){
        try{
            Product.Validate(Profiles.Root);
            return Directory.Exists(Profiles.Root)&&String.IsNullOrEmpty(Environment.GetEnvironmentVariable("MOCHY_DATA_DIR"))&&
                Environment.GetEnvironmentVariable("MOCHY_TOUR_DIR")==null;
        }catch{return false;}
    }
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    static extern SafeFileHandle CreateFile(string name,uint access,uint share,IntPtr security,int disposition,uint flags,IntPtr template);
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    static extern uint GetFinalPathNameByHandle(SafeFileHandle file,StringBuilder path,uint length,uint flags);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle file,int type,ref byte info,uint size);

    // Keep exclusive handles from validation through commit. Never reopen a checked path to delete it.
    readonly List<FileStream> files=new List<FileStream>();
    FileStream Reserve(string path){
        Check();
        if(!Profiles.Exists(path))throw new FileNotFoundException();
        var h=CreateFile(path,0x80010000,0,IntPtr.Zero,3,0x00200000,IntPtr.Zero);
        if(h.IsInvalid)throw new IOException("Locked",Marshal.GetHRForLastWin32Error());
        try{
            var full=new StringBuilder(1024);
            if(GetFinalPathNameByHandle(h,full,1024,0)==0||
                !String.Equals(full.ToString(),@"\\?\"+path,StringComparison.OrdinalIgnoreCase)||
                (File.GetAttributes(path)&(FileAttributes.ReparsePoint|FileAttributes.ReadOnly))!=0)throw new InvalidDataException();
            var stream=new FileStream(h,FileAccess.Read);
            files.Add(stream);return stream;
        }catch{h.Dispose();throw;}
    }
    static string Hash(Stream stream){
        using(var sha=SHA256.Create())return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-","");
    }
    static void Mark(FileStream s,bool remove){
        byte value=(byte)(remove?1:0);
        if(!SetFileInformationByHandle(s.SafeFileHandle,4,ref value,1))throw new IOException("Disposition",Marshal.GetHRForLastWin32Error());
    }
    void Check(){if(Cancel)throw new OperationCanceledException();}
    void Link(string path){
        if(!Profiles.Exists(path))return;
        string before;
        using(var input=File.OpenRead(path))before=Hash(input);
        try{Product.Shortcut(path,App,false);}catch(IOException){return;}
        if(Hash(Reserve(path))!=before)throw new InvalidDataException();
    }
#if TEST
    public bool Fail;
#endif
    public object Run(bool purge){
        bool committed=false,rollback=true;
        int marked=0;
        string code="error";
        try{
            Progress("prepare",0,true);Check();
            if(!Registered())return new {status="failed",code="notInstalled"};
            if(Running())return new {status="failed",code="running"};
            string hash,seedHash;
            using(var k=Registry.CurrentUser.OpenSubKey(Product.Key)){
                hash=(string)k.GetValue("RemovalHash");seedHash=(string)k.GetValue("LocaleHash");
            }
            if(Profiles.Exists(App)&&Hash(Reserve(App))!=Build.Hash)throw new InvalidDataException();
            if(Hash(Reserve(Self))!=hash)throw new InvalidDataException();
            string seed=Path.Combine(Dir,"Mochy.locale");
            if(Profiles.Exists(seed)&&Hash(Reserve(seed))!=seedHash)throw new InvalidDataException();
            Progress("prepare",18,true);
            if(purge){
                code="unsafeData";
                if(!CanPurge())throw new InvalidDataException();
                Profiles.Plan(Reserve,Check);code="error";
            }
            int main=files.Count;
            Progress("prepare",30,true);
            Link(Product.Menu);Link(Product.Desktop);
            if(Running())return new {status="failed",code="running"};
            Check();Commit=true;
            if(Cancel){Commit=false;Check();}
            Progress("removeFiles",35,false);
            for(int i=0;i<files.Count;i++){
                if(i==main)Progress("removeShortcuts",75,false);
                Mark(files[i],true);marked++;
                Progress(i<main?"removeFiles":"removeShortcuts",i<main?35+40*marked/main:75+15*(marked-main)/(files.Count-main),false);
            }
            if(main==files.Count)Progress("removeShortcuts",90,false);
            Progress("finalize",94,false);
#if TEST
            if(Fail)throw new IOException("Rollback injection");
#endif
            if(Product.Location()!=Dir)throw new InvalidDataException();
            Registry.CurrentUser.DeleteSubKey(Product.Key,true);
            committed=true;
        }catch(OperationCanceledException){return new {status="cancelled",unchanged=true};}
        catch(Exception ex){
            int e=ex.HResult&65535;
            if(e==32||e==33)code="locked";
        }finally{
            if(!committed)for(int i=marked-1;i>=0;i--)try{Mark(files[i],false);}catch{rollback=false;}
            foreach(var f in files)f.Dispose();
            files.Clear();
        }
        if(!committed)return new {status="failed",code=rollback?code:"error"};
        try{Directory.Delete(Dir,false);}catch{}
        Progress("finalize",99,false);
        return new {status="success",musicPreserved=true,dataOutcome=purge?"removed":"kept"};
    }
}
