using System;
using System.IO;
using System.Diagnostics;
using System.IO.Compression;
using System.Reflection;
using System.Windows.Forms;
using System.Threading;
[assembly: AssemblyTitle("Mochy Desktop")]
[assembly: AssemblyProduct("Mochy Desktop")]
#if REMOVE
[assembly: AssemblyDescription("Mochy Desktop Uninstaller")]
#else
[assembly: AssemblyDescription("Mochy Desktop Installer")]
#endif
[assembly: AssemblyVersion("1.0.8.0")]
[assembly: AssemblyFileVersion("1.0.8.0")]

class Bootstrap {
    [STAThread] static int Main(){
#if REMOVE
        // Release the installed image before the UI starts. No user-supplied deletion path.
        try{
            string installed=Path.Combine(Product.Validate(Product.Location()),"Uninstall.exe");
            if(String.Equals(Application.ExecutablePath,installed,StringComparison.OrdinalIgnoreCase)){
                string worker=Path.Combine(Path.GetTempPath(),"MochyRemove-"+Guid.NewGuid().ToString("N")+".exe");
                File.Copy(installed,worker,false);
                Process.Start(new ProcessStartInfo(worker){UseShellExecute=false,WorkingDirectory=Path.GetTempPath()});
                return 0;
            }
            if(!Path.GetFileName(Application.ExecutablePath).StartsWith("MochyRemove-")||
               Path.GetDirectoryName(Application.ExecutablePath)!=Path.GetTempPath().TrimEnd('\\'))return 1;
        }catch(Exception ex){MessageBox.Show(ex.Message,"Mochy Desktop");return 1;}
#endif
        string dir=Path.Combine(Path.GetTempPath(),"MochySetup-"+Guid.NewGuid().ToString("N"));
        try {
            Directory.CreateDirectory(dir);
            using(var source=Assembly.GetExecutingAssembly().GetManifestResourceStream("package"))
            using(var archive=new ZipArchive(source,ZipArchiveMode.Read)) archive.ExtractToDirectory(dir);
            var info=new ProcessStartInfo(Path.Combine(dir,"Host.exe")) {UseShellExecute=false,WorkingDirectory=dir};
            using(var p=Process.Start(info)){p.WaitForExit();return p.ExitCode;}
        }catch(Exception e){
            MessageBox.Show(e.Message,"Mochy Desktop",MessageBoxButtons.OK,MessageBoxIcon.Error);return 1;
        }finally{
            for(int i=0;i<20 && Directory.Exists(dir);i++){
                try{Directory.Delete(dir,true);}catch{Thread.Sleep(250);}
            }
        }
    }
}
