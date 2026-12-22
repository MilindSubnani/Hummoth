#if TEST
using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using Microsoft.Win32;
using System.Web.Script.Serialization;
class RemovalTests {
    static string path=Product.Root, data=Profiles.Root, app=Path.Combine(path,"Mochy.exe"), lib=Path.Combine(data,"Library.json");
    static void Expect(bool ok,string name){Console.WriteLine(name+" "+ok);if(!ok)throw new Exception(name);}
    static string Dump(object o){return new JavaScriptSerializer().Serialize(o);}
    static void Setup(){
        var result=new Engine{Progress=(a,b,c)=>{}}.Install(path,"es-419",true);
        Expect(Dump(result).Contains("success"),"install");
    }
    static void Write(string lang){
        Directory.CreateDirectory(data);
        File.WriteAllText(lib,"{\"songs\":[],\"events\":[],\"playlists\":[],\"settings\":{\"prefs\":{\"behavior\":{\"language\":\""+lang+"\"}}}}");
    }
    static string Run(bool purge,bool fail=false,bool cancel=false){
        var r=new Removal{Fail=fail};
        int last=-1;
        r.Progress=(a,b,c)=>{if(b<last)throw new Exception();last=b.Value;if(cancel&&c)r.Cancel=true;};
        string result=Dump(r.Run(purge));Console.WriteLine(result);
        if(result.Contains("success"))Expect(last==99&&Product.Location()==null&&!File.Exists(app)&&!File.Exists(Product.Menu)&&!File.Exists(Path.Combine(path,"Uninstall.exe")),"commit");
        return result;
    }
    [STAThread] static int Main(string[] args){
        if(!Build.TestId.StartsWith("MochyQA-")||Path.GetFileName(path)!=Build.TestId)return 2;
        Console.WriteLine(path);
        try{
            Setup();Write("fr");
            var music=Path.Combine(data,"Downloads","test.mp3");
            Directory.CreateDirectory(Path.GetDirectoryName(music));
            File.WriteAllText(music,"ID3");File.WriteAllText(Path.Combine(path,"mine.txt"),"private");
            string cache=Path.Combine(data,"remote-cover-cache-v1");
            Directory.CreateDirectory(cache);
            string cover=Path.Combine(cache,new string('a',64)+".cover"),foreign=Path.Combine(cache,new string('b',64)+".cover");
            File.WriteAllText(foreign,"ID3");
            using(var file=File.Create(cover)){
                byte[] bytes=new byte[72];bytes[0]=255;bytes[1]=216;bytes[2]=255;
                file.Write(new byte[8],0,8);
                using(var sha=System.Security.Cryptography.SHA256.Create())file.Write(sha.ComputeHash(bytes),0,32);
                file.Write(bytes,0,bytes.Length);
            }
            string instance=Path.Combine(data,"instance.lock");
            using(File.Create(instance))Expect(Run(false).Contains("running"),"active instance");
            Expect(new Removal().Language=="fr","saved preference overrides seed");
            Expect(Run(false,false,true).Contains("cancelled")&&File.Exists(app),"cancel");
            using(File.Open(lib,FileMode.Open,FileAccess.Read,FileShare.None))Expect(Run(true).Contains("locked")&&File.Exists(app),"locked data");
            using(File.Open(app,FileMode.Open,FileAccess.Read,FileShare.None))Expect(Run(false).Contains("locked")&&File.Exists(app),"locked player");
            Expect(Run(true,true).Contains("failed")&&File.Exists(app)&&Product.Location()==path&&File.Exists(lib)&&File.Exists(Product.Menu),"rollback");
            Expect(Run(false).Contains("kept")&&File.Exists(cover)&&File.Exists(lib)&&File.Exists(Path.Combine(path,"mine.txt")),"preserve");
            File.Delete(Path.Combine(path,"mine.txt"));
            Setup();
            File.WriteAllText(lib,"ID3");
            Expect(Run(true).Contains("unsafeData")&&File.ReadAllText(lib)=="ID3"&&File.Exists(app),"foreign data");
            Write("ko");
            var profiles=Path.Combine(data,"profiles");
            Directory.CreateDirectory(Path.Combine(profiles,"abc-1"));
            var reg=Path.Combine(profiles,"registry.json");
            File.WriteAllText(reg,"{\"active\":\"../\",\"profiles\":[{\"id\":\"../\"}]}");
            Expect(Run(true).Contains("unsafeData")&&File.Exists(lib),"traversal");
            File.WriteAllText(reg,"{\"active\":\"abc-1\",\"profiles\":[{\"id\":\"abc-1\"}]}");
            var other=Path.Combine(profiles,"abc-1","Library.json");
            File.Copy(lib,other);Write("fr");
            var captured=new Removal();
            Expect(captured.Language=="ko","active profile");
            Product.Shortcut(Product.Desktop,Path.Combine(Environment.SystemDirectory,"notepad.exe"),true);
            Expect(Run(true).Contains("removed")&&File.Exists(Product.Desktop)&&!File.Exists(lib)&&!File.Exists(other)&&!File.Exists(reg)&&File.ReadAllText(music)=="ID3","profiles + unrelated link + music");
            Expect(!File.Exists(cover)&&File.ReadAllText(foreign)=="ID3","cache signature");
            File.Delete(Product.Desktop);
            foreach(string lang in new[]{"en","pt-BR","fr","ko","unknown","es"}){
                Setup();Write(lang);
                string log=path+"-"+lang+".txt";
                string exe=Path.Combine(path,"Uninstall.exe");
                var info=new ProcessStartInfo(exe){UseShellExecute=false,WorkingDirectory=Path.GetTempPath()};
                info.EnvironmentVariables["QA_LANGUAGE"]=lang;
                using(var p=Process.Start(info))p.WaitForExit();
                for(int i=0;i<250&&!File.Exists(log);i++)Thread.Sleep(100);
                Console.WriteLine(File.Exists(log)?File.ReadAllText(log):"timeout");
                Expect(File.Exists(log)&&File.ReadAllText(log).StartsWith("OK")&&!File.Exists(app)&&File.Exists(lib)==(lang!="es"),"UI "+lang);
            }
            return 0;
        }catch(Exception ex){Console.Error.WriteLine(ex);return 1;}
        finally{
            Registry.CurrentUser.DeleteSubKey(Product.Key,false);
            foreach(var dir in new[]{path,data})if(Directory.Exists(dir))Directory.Delete(dir,true);
        }
    }
}
#endif
