using System;
using System.IO;
using Microsoft.Win32;
using System.Runtime.InteropServices;

static class Product {
#if TEST
    public const string Key=@"Software\MochyKitTest\"+Build.TestId;
    public static string Root=Path.Combine(Path.GetTempPath(),Build.TestId);
    public static string Menu=Path.Combine(Root,"Start.lnk"), Desktop=Path.Combine(Root,"Desktop.lnk");
#else
    public const string Key=@"Software\Microsoft\Windows\CurrentVersion\Uninstall\MochyDesktop.Unified";
    public static string Root=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"Programs","Mochy Desktop");
    public static string Menu=Link(Environment.SpecialFolder.Programs), Desktop=Link(Environment.SpecialFolder.DesktopDirectory);
    static string Link(Environment.SpecialFolder folder){
        return Path.Combine(Environment.GetFolderPath(folder),"Mochy Desktop.lnk");
    }
#endif
    public static string Location(){
        using(var k=Registry.CurrentUser.OpenSubKey(Key))return k==null?null:k.GetValue("InstallLocation") as string;
    }
    public static void Shortcut(string path,string target,bool create){
        dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic link=shell.CreateShortcut(path);
        try {
            if(create){
                link.TargetPath=target;link.WorkingDirectory=Path.GetDirectoryName(target);
                link.IconLocation=target+",0";link.Save();
            }else if(!String.Equals(link.TargetPath,target,StringComparison.OrdinalIgnoreCase))throw new IOException("Unrelated shortcut");
        }finally{Marshal.FinalReleaseComObject(link);Marshal.FinalReleaseComObject(shell);}
    }
    public static string Validate(string input){
        if(String.IsNullOrWhiteSpace(input)||input.Length>200||!System.Text.RegularExpressions.Regex.IsMatch(input,@"^[a-zA-Z]:\\")||
           input.IndexOf(':',2)>=0||input.IndexOfAny(new[]{'*','?','"','<','>','|'})>=0)throw new IOException("Path");
        string dir=Path.GetFullPath(input).TrimEnd('\\');
        if(dir.Length<5||!String.Equals(dir,input.TrimEnd('\\'),StringComparison.OrdinalIgnoreCase)||
           new DriveInfo(dir.Substring(0,3)).DriveType!=DriveType.Fixed)throw new IOException("Local path required");
        for(DirectoryInfo d=new DirectoryInfo(dir);d!=null;d=d.Parent)
            if(d.Exists&&(d.Attributes&FileAttributes.ReparsePoint)!=0)throw new IOException("Reparse point");
        return dir;
    }
}
