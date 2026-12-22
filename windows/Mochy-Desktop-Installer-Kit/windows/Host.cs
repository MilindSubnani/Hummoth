using System;
using System.IO;
using System.Drawing;
using System.Windows.Forms;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;
using System.Runtime.InteropServices;
using System.Web.Script.Serialization;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

partial class Host:Form {
    const string Page="https://mochy.invalid/index.html?mode=host";
    WebView2 web=new WebView2();
    JavaScriptSerializer json=new JavaScriptSerializer {MaxJsonLength=16384};
#if !REMOVE
    Engine engine;
#endif
    bool busy;
    [DllImport("user32.dll")]static extern bool ReleaseCapture();
    [DllImport("user32.dll")]static extern IntPtr SendMessage(IntPtr hwnd,int msg,int w,int l);
    [DllImport("user32.dll")]static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [STAThread] static int Main(){
        try{SetProcessDpiAwarenessContext(new IntPtr(-4));}catch{}
        using(var mutex=new Mutex(false,@"Local\MochyDesktopInstaller"+Build.TestId)){
            if(!mutex.WaitOne(0))return 1;
            Application.EnableVisualStyles();
            Application.Run(new Host());
            return Environment.ExitCode;
        }
    }
    Host(){
        Text="Mochy Desktop";Icon=Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        FormBorderStyle=FormBorderStyle.None;StartPosition=FormStartPosition.CenterScreen;
        var area=Screen.FromPoint(Cursor.Position).WorkingArea;
        float scale;using(var g=CreateGraphics())scale=g.DpiX/96;
        ClientSize=new Size(Math.Min(area.Width,(int)(960*scale)),Math.Min(area.Height,(int)(561*scale)));
        BackColor=Color.FromArgb(11,12,15);web.DefaultBackgroundColor=BackColor;
        web.Dock=DockStyle.Fill;Controls.Add(web);
        FormClosing+=(s,e)=>{if(busy){e.Cancel=true;if(!engine.Commit)engine.Cancel=true;}};
        Shown+=Init;
    }
    async void Init(object sender,EventArgs args){
        try{
            var root=AppDomain.CurrentDomain.BaseDirectory;
            var env=await CoreWebView2Environment.CreateAsync(null,Path.Combine(root,"cache"));
            await web.EnsureCoreWebView2Async(env);
            var w=web.CoreWebView2;
            w.Settings.AreDevToolsEnabled=false;w.Settings.AreDefaultContextMenusEnabled=false;
            w.Settings.AreBrowserAcceleratorKeysEnabled=false;w.Settings.IsZoomControlEnabled=false;
            w.Settings.AreHostObjectsAllowed=false;
            w.SetVirtualHostNameToFolderMapping("mochy.invalid",Path.Combine(root,"web"),CoreWebView2HostResourceAccessKind.Deny);
            w.NavigationStarting+=(s,e)=>{e.Cancel=e.Uri!=Page;};
            w.NewWindowRequested+=(s,e)=>e.Handled=true;
            w.PermissionRequested+=(s,e)=>e.State=CoreWebView2PermissionState.Deny;
            w.WebMessageReceived+=Message;
            w.ProcessFailed+=(s,e)=>{if(e.ProcessFailedKind==CoreWebView2ProcessFailedKind.BrowserProcessExited){Environment.ExitCode=2;Close();}};
#if TEST
            w.NavigationCompleted+=Smoke;
#endif
            w.Navigate(Page);
        }catch(Exception ex){
#if TEST
            File.WriteAllText("error.txt",ex.ToString());
#else
            MessageBox.Show("Mochy Desktop requires Microsoft Edge WebView2 Runtime.\nhttps://developer.microsoft.com/microsoft-edge/webview2/","Mochy Desktop");
#endif
            Environment.ExitCode=2;Close();
        }
    }
    void Send(object msg){web.CoreWebView2.PostWebMessageAsJson(json.Serialize(msg));}
#if !REMOVE
    bool launching;
    void LaunchPlayer(int request){
        if(IsDisposed)return;
        try{
            string target=engine.Target;
            if(Engine.Hash(target)!=Build.Hash)throw new InvalidDataException();
            Hide();
#if TEST
            Environment.SetEnvironmentVariable("MOCHY_DATA_DIR",Product.Root+"-profile");
            File.AppendAllText(Product.Root+".launch"," visibleBeforeStart="+Visible);
#endif
            using(var player=Process.Start(new ProcessStartInfo(target){
                UseShellExecute=false,WorkingDirectory=Path.GetDirectoryName(target)
            })){
                if(player==null)throw new InvalidOperationException();
            }
        }catch{
            launching=false;
            Show();Activate();
            Send(new {id=request,ok=false});
            return;
        }
        // Close outside WebView2's message callback after Windows accepted the launch.
        Close();
    }
    async void Message(object sender,CoreWebView2WebMessageReceivedEventArgs args){
        if(args.Source!=Page)return;
        int id=0;
        try{
            dynamic req=json.DeserializeObject(args.WebMessageAsJson);
            id=(int)req["id"];string method=req["method"];
            var data=req["data"];object result=null;
            switch(method){
                case "defaults":
                    result=new {installDir=Product.Location()??Product.Root,desktopShortcut=Product.Location()==null||File.Exists(Product.Desktop)};break;
                case "install":
                    if(busy||(engine!=null&&engine.Target!=null))throw new InvalidOperationException();
                    string op=data["operationId"],dir=data["installDir"],locale=data["locale"];
                    bool desktop=data["desktopShortcut"];
                    if(op.Length>80)throw new InvalidDataException();
                    engine=new Engine{Operation=op};
                    engine.Progress=(phase,percent,cancellable)=>BeginInvoke(new Action(()=>Send(new {progress=new {operationId=op,phase,percent,cancellable}})));
                    busy=true;
                    try{
                        var completion=new TaskCompletionSource<object>();
                        var worker=new Thread(()=>completion.SetResult(engine.Install(dir,locale,desktop)));
                        worker.SetApartmentState(ApartmentState.STA);worker.Start();
                        result=await completion.Task;
                    }finally{busy=false;}
                    break;
                case "cancel":if(busy&&engine.Operation==data["operationId"]&&!engine.Commit)engine.Cancel=true;break;
                case "close":if(!busy&&!launching)BeginInvoke(new Action(Close));return;
                case "launch":
                    if(launching||busy||engine==null||engine.Target==null)throw new InvalidOperationException();
                    launching=true;
                    BeginInvoke(new Action(()=>LaunchPlayer(id)));
                    return;
                case "drag":ReleaseCapture();SendMessage(Handle,0xA1,2,0);break;
                case "minimize":WindowState=FormWindowState.Minimized;break;
                case "maximize":WindowState=WindowState==FormWindowState.Maximized?FormWindowState.Normal:FormWindowState.Maximized;break;
                case "folder":
                    if(busy)return;
                    using(var dialog=new FolderBrowserDialog()){
                        if(dialog.ShowDialog(this)==DialogResult.OK)result=dialog.SelectedPath;
                    }break;
                default:throw new InvalidOperationException();
            }
            Send(new {id,ok=true,value=result});
        }catch{if(!IsDisposed)Send(new {id,ok=false});}
    }
#if TEST
    async void Smoke(object sender,CoreWebView2NavigationCompletedEventArgs args){
        try{
            var w=web.CoreWebView2;
            for(int i=0;i<60;i++){
                await Task.Delay(250);
                if(await w.ExecuteScriptAsync("!!document.querySelector('#language')")=="true")break;
            }
            await Task.Delay(800);
            const string time="document.querySelector('video.visible')?.currentTime || 0";
            var first=await w.ExecuteScriptAsync(time);
            await Task.Delay(600);
            var second=await w.ExecuteScriptAsync(time);
            var motion=await w.ExecuteScriptAsync("matchMedia('(prefers-reduced-motion: reduce)').matches");
            File.WriteAllText("autoplay.txt","reduced="+motion+" first="+first+" second="+second);
            if(double.Parse(second,System.Globalization.CultureInfo.InvariantCulture)<=double.Parse(first,System.Globalization.CultureInfo.InvariantCulture))throw new Exception("No automatic playback");
            if(await w.ExecuteScriptAsync("!document.querySelector('#motion') && document.querySelector('.window-controls').children.length===3")!="true")throw new Exception("Unexpected titlebar controls");
            File.AppendAllText("autoplay.txt"," titlebar OK");
            foreach(var lang in new[]{"en","ko","fr","pt-BR","es-419","setup","progress","finish"}){
                if(lang=="setup")await w.ExecuteScriptAsync("document.querySelector('#next').click()");
                else if(lang=="progress")await w.ExecuteScriptAsync("document.querySelector('#install').click()");
                else if(lang=="finish"){for(int i=0;i<80&&busy;i++)await Task.Delay(100);}
                else await w.ExecuteScriptAsync("(()=>{let l=document.querySelector('#language');l.value='"+lang+"';l.dispatchEvent(new Event('change'))})()");
                await Task.Delay(lang=="progress"?160:700);
                var info=await w.ExecuteScriptAsync("JSON.stringify([document.documentElement.lang,document.querySelector('h1')?.innerText,document.body.scrollHeight,innerHeight,document.querySelector('video.visible')?.src,document.querySelector('video.visible')?.currentTime,!!document.querySelector('#open')])");
                File.AppendAllText("smoke.txt",lang+" "+info+"\n");
                using(var f=File.Create(lang+".png"))await w.CapturePreviewAsync(CoreWebView2CapturePreviewImageFormat.Png,f);
            }
            if(await w.ExecuteScriptAsync("document.querySelector('#open')?.innerText")!="\"Abrir Mochy\"")throw new Exception("Open button");
            var log=Product.Root+".launch";
            File.WriteAllText(log,"Host "+Process.GetCurrentProcess().Id+" Abrir Mochy "+DateTime.UtcNow.ToString("O"));
            FormClosed+=(s,e)=>File.AppendAllText(log," closed "+DateTime.UtcNow.ToString("O"));
            using(File.Open(engine.Target,FileMode.Open,FileAccess.Read,FileShare.None)){
                await w.ExecuteScriptAsync("document.querySelector('#open').click()");
                await Task.Delay(700);
                if(!Visible||launching||await w.ExecuteScriptAsync("document.querySelector('#open').disabled")!="false")throw new Exception("No retry");
                File.AppendAllText(log," lockedRetry=OK");
            }
            await w.ExecuteScriptAsync("document.querySelector('#open').click()");
            return;
        }catch(Exception e){if(IsDisposed)return;File.WriteAllText(Product.Root+".launch",e.ToString());Environment.ExitCode=3;}
        Close();
    }
#endif
#endif
}
